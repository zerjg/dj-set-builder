//! Библиотека: выбор папки, сканирование, теги, слежение (SPEC §6.1, LIB-01…08).
//!
//! КОНТРАКТ ЭТАПА 2 (зафиксирован координатором; сигнатуры и типы не менять без согласования):
//!
//! Команды:
//! - `pick_library_root() -> Result<Option<String>, AppError>` — нативный диалог выбора папки (LIB-01).
//!   `None`, если пользователь отменил. Не блокирует главный поток.
//! - `scan_library(root, scanId) -> Result<LibraryScan, AppError>` (D-18: `scanId` выдаёт UI, строго
//!   возрастающий; запрос с `scanId` ≤ последнего принятого отклоняется с `Superseded`; корень проверяется
//!   ДО остановки текущего сканирования — при ошибке текущая библиотека продолжает работать) —
//!   быстрое сканирование по именам (LIB-02, LIB-04).
//!   Возвращает дерево и треки без тегов (`title`/`artist`/`duration`… отсутствуют).
//!   Побочные эффекты: отменяет предыдущее сканирование и слежение, запускает фоновую загрузку тегов
//!   (события `library:meta`) и слежение за папкой (события `library:changed`).
//!   Повторный вызов с тем же корнем — «Пересканировать» (LIB-06).
//!
//! События (каждое несёт `scanId` того сканирования, к которому относится; UI игнорирует чужие):
//! - `library:meta` — `LibraryMetaEvent { scanId, tracks }` — пачки треков с тегами.
//! - `library:changed` — `LibraryChangedEvent { scanId, rootAvailable, tree, added, removed }` — новое
//!   дерево после изменений на диске (LIB-05). `added` — новые треки без тегов (теги придут через
//!   `library:meta`), `removed` — id исчезнувших треков. `rootAvailable: false` — корень недоступен
//!   (`tree` — последнее известное дерево, `added`/`removed` пусты); когда корень вернётся, придёт
//!   событие с `true`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tauri_specta::Event;

pub(crate) mod meta;
mod natural;
pub(crate) mod path;
pub(crate) mod scan;
mod state;
mod watch;

pub use state::LibraryState;

use crate::model::{AppError, AppErrorCode, FolderNode, Track, TrackId};

/// Результат `scan_library`.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScan {
    /// Номер сканирования, выданный UI (D-18).
    pub scan_id: u32,
    /// Корень в нормализованном виде (D-17).
    pub root: String,
    pub tree: FolderNode,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "library:meta")]
pub struct LibraryMetaEvent {
    pub scan_id: u32,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "library:changed")]
pub struct LibraryChangedEvent {
    pub scan_id: u32,
    /// `false` — корень недоступен (диск отключён, папка удалена): `tree` — последнее известное
    /// дерево, `added`/`removed` пусты. Когда корень снова доступен, приходит событие с `true`.
    pub root_available: bool,
    pub tree: FolderNode,
    pub added: Vec<Track>,
    pub removed: Vec<TrackId>,
}

#[tauri::command]
pub async fn pick_library_root(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    // Повторный вход: диалог уже открыт. Флаг сбрасывается при выходе из функции, в том числе
    // если колбэк диалога не был вызван.
    let state = app.state::<LibraryState>();
    let Some(_guard) = state.begin_dialog() else {
        return Ok(None);
    };

    let (tx, rx) = tokio::sync::oneshot::channel();
    // Неблокирующий вариант: диалог открывается сам, результат приходит в колбэк.
    let mut dialog = app.dialog().file();
    // Модальный лист поверх главного окна (macOS), без него диалог можно открыть повторно.
    let main_window = app.get_webview_window("main");
    if let Some(w) = main_window.as_ref() {
        dialog = dialog.set_parent(w);
    }
    dialog.pick_folder(move |picked| {
        let _ = tx.send(picked);
    });
    let picked = rx.await.map_err(|_| {
        AppError::new(
            AppErrorCode::Internal,
            "Диалог выбора папки закрылся с ошибкой",
        )
    })?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let p = picked.into_path().map_err(|e| {
        AppError::new(
            AppErrorCode::Io,
            format!("Не удалось получить путь к папке: {e}"),
        )
    })?;
    path::path_to_id(&p).map(Some).ok_or_else(|| {
        AppError::new(
            AppErrorCode::Io,
            "Путь к папке содержит символы, которые не удаётся обработать",
        )
    })
}

/// Запускает фоновую загрузку тегов (события `library:meta`).
fn spawn_meta(app: &tauri::AppHandle, scan_id: u32, cancel: &Arc<AtomicBool>, tracks: Vec<Track>) {
    let state = app.state::<LibraryState>();
    let Some(pool) = state.pool() else {
        return;
    };
    if tracks.is_empty() {
        return;
    }
    let app = app.clone();
    let cancel = Arc::clone(cancel);
    std::thread::spawn(move || {
        meta::load_meta(&pool, tracks, &cancel, |batch| {
            if let Err(e) = (LibraryMetaEvent {
                scan_id,
                tracks: batch,
            })
            .emit(&app)
            {
                eprintln!("[library] не удалось отправить library:meta: {e}");
            }
        });
    });
}

/// Отправляет результаты слежения в UI.
struct EmitSink {
    app: tauri::AppHandle,
    scan_id: u32,
    cancel: Arc<AtomicBool>,
}

impl watch::Sink for EmitSink {
    fn changed(&mut self, change: watch::Change) {
        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        let watch::Change {
            root_available,
            tree,
            added,
            removed,
        } = change;
        let ev = LibraryChangedEvent {
            scan_id: self.scan_id,
            root_available,
            tree,
            added: added.clone(),
            removed,
        };
        if let Err(e) = ev.emit(&self.app) {
            eprintln!("[library] не удалось отправить library:changed: {e}");
        }
        spawn_meta(&self.app, self.scan_id, &self.cancel, added);
    }

    fn modified(&mut self, tracks: Vec<Track>) {
        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        spawn_meta(&self.app, self.scan_id, &self.cancel, tracks);
    }
}

/// Шаги (а)–(в) D-18: устаревший `scan_id` отклоняется, корень проверяется до остановки
/// текущей библиотеки (при ошибке она продолжает работать), затем `scan_id` принимается
/// и предыдущие загрузка тегов и слежение отменяются. Возвращает нормализованный корень
/// и флаг отмены нового сканирования.
fn begin_scan(
    state: &LibraryState,
    root: &str,
    scan_id: u32,
    validate_session_path: impl FnOnce(&std::path::Path) -> Result<(), AppError>,
) -> Result<(PathBuf, Arc<AtomicBool>), AppError> {
    state.check_fresh(scan_id)?;
    let norm = path::normalize_path(std::path::Path::new(root));
    scan::check_root(&norm)?;
    validate_session_path(&norm)?;
    let cancel = state.accept(scan_id, norm.to_str().map(str::to_owned))?;
    Ok((norm, cancel))
}

fn join_error(e: tauri::Error) -> AppError {
    AppError::new(
        AppErrorCode::Internal,
        format!("Сканирование прервано: {e}"),
    )
}

#[tauri::command]
pub async fn scan_library(
    app: tauri::AppHandle,
    root: String,
    scan_id: u32,
) -> Result<LibraryScan, AppError> {
    let started = std::time::Instant::now();
    let app_for_begin = app.clone();
    let (norm, cancel) = tauri::async_runtime::spawn_blocking(move || {
        begin_scan(
            &app_for_begin.state::<LibraryState>(),
            &root,
            scan_id,
            |root| crate::session::check_library_root(&app_for_begin, root),
        )
    })
    .await
    .map_err(join_error)??;

    let norm_for_scan = norm.clone();
    let result = tauri::async_runtime::spawn_blocking(move || scan::scan_tree(&norm_for_scan))
        .await
        .map_err(join_error)??;

    // Пока шёл обход, мог прийти более новый scan_id: фон не запускаем.
    if cancel.load(Ordering::Relaxed) || !app.state::<LibraryState>().is_current(scan_id) {
        return Err(AppError::new(
            AppErrorCode::Superseded,
            format!("Запрос {scan_id} устарел: началось более новое сканирование"),
        ));
    }

    // Окно между `accept` и обходом узкое: если корень исчез именно в нём, обход вернул ошибку
    // выше, а прежнее слежение уже остановлено `accept`-ом. Перезапустить слежение прежнего
    // корня здесь нельзя (UI получает ошибку и сам решает, что делать), поэтому поведение
    // оставлено как есть.
    let scan::ScanResult { tree, tracks, .. } = result;
    // NFR-01: дерево готово к отправке в UI.
    eprintln!(
        "[perf] сканирование: {} файлов, дерево за {}",
        tracks.len(),
        crate::perf::ms(started.elapsed())
    );
    spawn_meta(&app, scan_id, &cancel, tracks.clone());
    watch::spawn(
        norm.clone(),
        tree.clone(),
        watch::known_from(&tracks),
        Arc::clone(&cancel),
        watch::TIMING,
        EmitSink {
            app: app.clone(),
            scan_id,
            cancel,
        },
    );

    Ok(LibraryScan {
        scan_id,
        root: norm.to_string_lossy().into_owned(),
        tree,
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_error_keeps_current_library_running() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let state = LibraryState::new();
        let (_, cancel1) = begin_scan(&state, &root, 1, |_| Ok(())).unwrap();

        // Несуществующий корень и файл вместо папки: ошибка, текущее состояние не тронуто.
        let missing = dir.path().join("nope").to_string_lossy().into_owned();
        let e = begin_scan(&state, &missing, 2, |_| Ok(())).unwrap_err();
        assert_eq!(e.code, AppErrorCode::NotFound);
        let file = dir.path().join("f.mp3");
        std::fs::write(&file, b"x").unwrap();
        let e = begin_scan(&state, &file.to_string_lossy(), 2, |_| Ok(())).unwrap_err();
        assert_eq!(e.code, AppErrorCode::NotADirectory);
        assert!(
            !cancel1.load(Ordering::Relaxed),
            "слежение не должно остановиться"
        );
        assert!(state.is_current(1));

        // Номер 2 не «сгорел»: успешный запрос с ним принимается и отменяет предыдущий.
        let (_, cancel2) = begin_scan(&state, &root, 2, |_| Ok(())).unwrap();
        assert!(cancel1.load(Ordering::Relaxed));
        assert!(!cancel2.load(Ordering::Relaxed));
    }

    #[test]
    fn root_containing_session_is_rejected_before_switching_library() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("Музыка");
        std::fs::create_dir(&music).unwrap();
        let session = dir.path().join("Данные").join("session.json");
        let validate =
            |root: &std::path::Path| crate::session::validate_library_root(&session, root);
        let state = LibraryState::new();
        let music = music.to_str().unwrap();
        let (_, cancel) = begin_scan(&state, music, 1, validate).unwrap();

        let err = begin_scan(&state, dir.path().to_str().unwrap(), 2, validate).unwrap_err();
        assert_eq!(err.code, AppErrorCode::PermissionDenied);
        assert!(err.message.contains("хранится файл сессии"));
        assert!(state.is_current(1));
        assert_eq!(
            state.active_root(),
            path::path_to_id(std::path::Path::new(music))
        );
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(!session.exists());
        assert!(begin_scan(&state, music, 2, validate).is_ok());
    }

    #[test]
    fn begin_scan_rejects_stale_ids_before_touching_anything() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let state = LibraryState::new();
        let (_, c3) = begin_scan(&state, &root, 3, |_| Ok(())).unwrap();
        // Устаревший запрос с несуществующим корнем получает Superseded, а не NotFound.
        for id in [3, 2] {
            let e = begin_scan(&state, "/definitely/not/here", id, |_| Ok(())).unwrap_err();
            assert_eq!(e.code, AppErrorCode::Superseded);
            let e = begin_scan(&state, &root, id, |_| Ok(())).unwrap_err();
            assert_eq!(e.code, AppErrorCode::Superseded);
        }
        assert!(!c3.load(Ordering::Relaxed));
        assert!(state.is_current(3));
    }
}
