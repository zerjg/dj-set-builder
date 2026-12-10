//! Библиотека: выбор папки, сканирование, теги, слежение (SPEC §6.1, LIB-01…08).
//!
//! КОНТРАКТ ЭТАПА 2 (зафиксирован координатором; сигнатуры и типы не менять без согласования):
//!
//! Команды:
//! - `pick_library_root() -> Result<Option<String>, AppError>` — нативный диалог выбора папки (LIB-01).
//!   `None`, если пользователь отменил. Не блокирует главный поток.
//! - `scan_library(root, scanId) -> Result<LibraryScan, AppError>` (D-18: `scanId` выдаёт UI, строго
//!   возрастающий; запрос с `scanId` ≤ последнего принятого отклоняется с `Superseded`; корень проверяется
//!   ДО остановки текущего сканирования — при ошибке текущая библиотека продолжает работать) — быстрое сканирование по именам (LIB-02, LIB-04).
//!   Возвращает дерево и треки без тегов (`title`/`artist`/`duration`… отсутствуют).
//!   Побочные эффекты: отменяет предыдущее сканирование и слежение, запускает фоновую загрузку тегов
//!   (события `library:meta`) и слежение за папкой (события `library:changed`).
//!   Повторный вызов с тем же корнем — «Пересканировать» (LIB-06).
//!
//! События (каждое несёт `scanId` того сканирования, к которому относится; UI игнорирует чужие):
//! - `library:meta` — `LibraryMetaEvent { scanId, tracks }` — пачки треков с тегами.
//! - `library:changed` — `LibraryChangedEvent { scanId, tree, added, removed }` — новое дерево после
//!   изменений на диске (LIB-05). `added` — новые треки без тегов (теги придут через `library:meta`),
//!   `removed` — id исчезнувших треков.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use specta::Type;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tauri_specta::Event;

mod meta;
mod natural;
mod path;
mod scan;
mod state;
mod watch;

pub use state::LibraryState;

use crate::model::{AppError, AppErrorCode, FolderNode, Track, TrackId};

/// Результат `scan_library`.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScan {
    /// Номер сканирования, растёт с каждым вызовом `scan_library`.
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

/// Задержка перед первым событием после возврата `scan_library`: UI принимает события только
/// после того, как получил ответ команды и запомнил `scanId`.
const EMIT_DELAY: Duration = Duration::from_millis(250);

#[tauri::command]
pub async fn pick_library_root(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // Неблокирующий вариант: диалог открывается сам, результат приходит в колбэк.
    app.dialog().file().pick_folder(move |picked| {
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

/// Запускает фоновую загрузку тегов. Первая пачка уходит не раньше `EMIT_DELAY`.
fn spawn_meta(
    app: &tauri::AppHandle,
    scan_id: u32,
    cancel: &Arc<std::sync::atomic::AtomicBool>,
    tracks: Vec<Track>,
) {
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
        std::thread::sleep(EMIT_DELAY);
        if cancel.load(Ordering::Relaxed) {
            return;
        }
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

#[tauri::command]
pub async fn scan_library(
    app: tauri::AppHandle,
    root: String,
    scan_id: u32,
) -> Result<LibraryScan, AppError> {
    // TODO(координатор, D-18): scan_id выдаёт UI; см. контракт в начале файла.
    let _ = scan_id;
    let (scan_id, cancel) = app.state::<LibraryState>().begin();
    let root_for_task = root.clone();
    let (root_norm, result) =
        tauri::async_runtime::spawn_blocking(move || scan::scan_root_str(&root_for_task))
            .await
            .map_err(|e| {
                AppError::new(
                    AppErrorCode::Internal,
                    format!("Сканирование прервано: {e}"),
                )
            })??;

    let scan::ScanResult { tree, tracks, .. } = result;

    if app.state::<LibraryState>().is_current(scan_id) {
        spawn_meta(&app, scan_id, &cancel, tracks.clone());

        let initial: HashSet<TrackId> = tracks.iter().map(|t| t.id.clone()).collect();
        let app2 = app.clone();
        let cancel2 = Arc::clone(&cancel);
        let ready_at = std::time::Instant::now() + EMIT_DELAY;
        let watcher = watch::start_watch(
            Path::new(&root_norm),
            initial,
            Arc::clone(&cancel),
            move |change| {
                let wait = ready_at.saturating_duration_since(std::time::Instant::now());
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
                if cancel2.load(Ordering::Relaxed) {
                    return;
                }
                let watch::Change {
                    tree,
                    added,
                    removed,
                } = change;
                let ev = LibraryChangedEvent {
                    scan_id,
                    // TODO(исполнитель): реальная доступность корня (LIB-05, §8.3).
                    root_available: true,
                    tree,
                    added: added.clone(),
                    removed,
                };
                if let Err(e) = ev.emit(&app2) {
                    eprintln!("[library] не удалось отправить library:changed: {e}");
                }
                spawn_meta(&app2, scan_id, &cancel2, added);
            },
        );
        match watcher {
            Ok(w) => app.state::<LibraryState>().set_watcher(scan_id, w),
            Err(e) => eprintln!("[library] слежение не запущено: {e}"),
        }
    }

    Ok(LibraryScan {
        scan_id,
        root: root_norm,
        tree,
        tracks,
    })
}
