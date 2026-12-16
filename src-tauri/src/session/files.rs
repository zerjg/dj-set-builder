//! Копия и импорт сессии, показ файла сессии, проверка и перепривязка треков (SES-07, SES-08, CFG-04).

use std::path::{Path, PathBuf};

use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, FilePath};

use super::{
    cached_path, error, inside, read, refresh_statuses, reset_root_inside, save, validate,
    ReadResult, Session, SessionLoad, SessionState, MIGRATED_V1_NOTICE,
};
use crate::library::{scan, LibraryState};
use crate::model::{AppError, AppErrorCode, TrackStatus};

enum DialogKind {
    Open,
    Save(String),
}

/// Нативный диалог выбора файла поверх главного окна. Один диалог на приложение: повторный вызов,
/// пока диалог открыт, возвращает `None`.
async fn file_dialog(
    app: &tauri::AppHandle,
    kind: DialogKind,
    filter: (&str, &[&str]),
    start_dir: Option<PathBuf>,
) -> Result<Option<PathBuf>, AppError> {
    let library = app.state::<LibraryState>();
    let Some(_guard) = library.begin_dialog() else {
        return Ok(None);
    };
    let (tx, rx) = tokio::sync::oneshot::channel::<Option<FilePath>>();
    let mut dialog = app.dialog().file().add_filter(filter.0, filter.1);
    if let Some(w) = app.get_webview_window("main").as_ref() {
        dialog = dialog.set_parent(w);
    }
    if let Some(dir) = start_dir.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    match kind {
        DialogKind::Open => dialog.pick_file(move |p| {
            let _ = tx.send(p);
        }),
        DialogKind::Save(name) => dialog.set_file_name(name).save_file(move |p| {
            let _ = tx.send(p);
        }),
    }
    let picked = rx
        .await
        .map_err(|_| error("диалог выбора файла закрылся с ошибкой"))?;
    picked
        .map(|p| p.into_path().map_err(|e| error(e.to_string())))
        .transpose()
}

fn session_file(app: &tauri::AppHandle) -> Result<PathBuf, AppError> {
    let root = app.state::<LibraryState>().active_root();
    cached_path(&app.state::<SessionState>(), app, root.as_deref())
}

/// Копия сессии в выбранный файл (SES-07). Папка библиотеки (NFR-06) и файлы самой сессии
/// не принимаются.
pub(crate) fn write_copy(
    target: &Path,
    session: &Session,
    live: &Path,
    roots: &[&str],
) -> Result<(), AppError> {
    if !validate(session) {
        return Err(error("некорректная структура сессии"));
    }
    if roots.iter().any(|root| inside(target, Path::new(root))) {
        return Err(AppError::new(
            AppErrorCode::PermissionDenied,
            "Копию нельзя сохранить в папку библиотеки: приложение ничего не пишет в неё. Выберите другую папку.",
        ));
    }
    let backup = super::backup_path(live);
    if inside(target, live) || inside(target, &backup) {
        return Err(AppError::new(
            AppErrorCode::PermissionDenied,
            "Нельзя сохранить копию поверх рабочего файла сессии. Выберите другое имя.",
        ));
    }
    let bytes = serde_json::to_vec_pretty(session).map_err(error)?;
    super::atomic_write(target, &bytes)
}

/// Чтение сессии из файла для импорта: те же миграции и проверки, что при запуске (SES-06).
pub(crate) fn read_import(source: &Path, live: &Path) -> Result<SessionLoad, AppError> {
    let (mut session, migrated) = match read(source)? {
        ReadResult::Valid(s, migrated) => (*s, migrated),
        ReadResult::Newer => {
            return Err(error(
                "файл создан более новой версией приложения и не может быть загружен",
            ))
        }
        ReadResult::Missing => return Err(error("файл не найден")),
        ReadResult::Invalid => return Err(error("файл повреждён или не является сессией")),
    };
    let mut notice = migrated.then(|| MIGRATED_V1_NOTICE.to_string());
    if let Some(message) = reset_root_inside(&mut session, live) {
        notice = Some(match notice {
            Some(previous) => format!("{previous} {message}"),
            None => message.into(),
        });
    }
    refresh_statuses(&mut session);
    Ok(SessionLoad {
        session: Some(session),
        notice,
        read_only: false,
    })
}

#[tauri::command]
pub async fn session_save_copy(
    app: tauri::AppHandle,
    session: Session,
) -> Result<Option<String>, AppError> {
    let live = session_file(&app)?;
    let name = format!("{}.json", crate::export::clean_name(&session.set_name));
    let start = dirs_documents(&app);
    let Some(target) =
        file_dialog(&app, DialogKind::Save(name), ("Сессия", &["json"]), start).await?
    else {
        return Ok(None);
    };
    let target = if target.extension().is_none() {
        target.with_extension("json")
    } else {
        target
    };
    let active = app.state::<LibraryState>().active_root();
    tauri::async_runtime::spawn_blocking(move || {
        let roots: Vec<&str> = active
            .as_deref()
            .into_iter()
            .chain(session.library_root.as_deref())
            .collect();
        write_copy(&target, &session, &live, &roots)?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
    .map_err(error)?
}

/// SES-07: выбрать файл, проверить его и сделать рабочей сессией. Текущий `session.json`
/// копируется в `session.bak.json` (SES-02). `None` — пользователь отменил выбор.
#[tauri::command]
pub async fn session_import(app: tauri::AppHandle) -> Result<Option<SessionLoad>, AppError> {
    let start = dirs_documents(&app);
    let Some(source) = file_dialog(&app, DialogKind::Open, ("Сессия", &["json"]), start).await?
    else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<SessionState>();
        let _guard = state.lock.lock().unwrap_or_else(|e| e.into_inner());
        let root = app.state::<LibraryState>().active_root();
        let live = cached_path(&state, &app, root.as_deref())?;
        let loaded = read_import(&source, &live)?;
        if let Some(session) = loaded.session.as_ref() {
            save(&live, session)?;
        }
        Ok(Some(loaded))
    })
    .await
    .map_err(error)?
}

/// SES-07, CFG-04: показать файл сессии в Finder/Explorer (или его папку, если файла ещё нет).
#[tauri::command]
pub async fn session_reveal(app: tauri::AppHandle) -> Result<(), AppError> {
    let file = session_file(&app)?;
    tauri::async_runtime::spawn_blocking(move || reveal(&file))
        .await
        .map_err(error)?
}

fn reveal(file: &Path) -> Result<(), AppError> {
    let dir = file
        .parent()
        .ok_or_else(|| error("неизвестная папка сессии"))?;
    std::fs::create_dir_all(dir).map_err(error)?;
    let mut command;
    #[cfg(target_os = "macos")]
    {
        command = std::process::Command::new("open");
        if file.is_file() {
            command.arg("-R").arg(file);
        } else {
            command.arg(dir);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command = std::process::Command::new("explorer");
        if file.is_file() {
            // Explorer разбирает `/select,"путь"` сам: стандартное экранирование Rust ломает пути с пробелами.
            command.raw_arg(format!("/select,\"{}\"", file.display()));
        } else {
            command.arg(dir);
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        command = std::process::Command::new("xdg-open");
        command.arg(dir);
    }
    // Explorer возвращает ненулевой код и при успехе: ждём только запуска процесса.
    command.spawn().map(|_| ()).map_err(error)
}

/// SES-08: существует ли файл каждого трека.
#[tauri::command]
pub async fn check_tracks(ids: Vec<String>) -> Result<Vec<TrackStatus>, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        ids.iter()
            .map(|id| {
                if Path::new(id).is_file() {
                    TrackStatus::Ok
                } else {
                    TrackStatus::Missing
                }
            })
            .collect()
    })
    .await
    .map_err(error)
}

/// SES-08 «Указать файл…»: выбрать музыкальный файл, начиная с папки пропавшего.
#[tauri::command]
pub async fn pick_audio_file(
    app: tauri::AppHandle,
    near: Option<String>,
) -> Result<Option<String>, AppError> {
    let start = near.and_then(|p| {
        Path::new(&p)
            .ancestors()
            .skip(1)
            .find(|d| d.is_dir())
            .map(Path::to_path_buf)
    });
    let picked = file_dialog(
        &app,
        DialogKind::Open,
        ("Музыка", scan::SUPPORTED_EXTENSIONS),
        start,
    )
    .await?;
    Ok(picked.map(|p| p.to_string_lossy().into_owned()))
}

fn dirs_documents(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().document_dir().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_refuses_library_and_live_files() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("app").join("session.json");
        let lib = dir.path().join("Музыка");
        std::fs::create_dir_all(&lib).unwrap();
        let session = super::super::tests::sample();
        let lib_str = lib.to_string_lossy().into_owned();
        assert!(write_copy(&lib.join("копия.json"), &session, &live, &[&lib_str]).is_err());
        assert!(write_copy(&live, &session, &live, &[]).is_err());
        assert!(write_copy(
            &dir.path().join("app").join("session.bak.json"),
            &session,
            &live,
            &[]
        )
        .is_err());
        let target = dir.path().join("Копии").join("сет.json");
        write_copy(&target, &session, &live, &[&lib_str]).unwrap();
        assert!(matches!(read(&target).unwrap(), ReadResult::Valid(..)));
    }

    #[test]
    fn import_migrates_and_rejects_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("session.json");
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, b"{}").unwrap();
        assert!(read_import(&bad, &live).is_err());
        std::fs::write(&bad, b"{\"version\":99}").unwrap();
        assert!(read_import(&bad, &live).is_err());

        let mut session = super::super::tests::sample();
        let missing = dir.path().join("нет.mp3").to_string_lossy().into_owned();
        let mut track = scan::make_track(missing.clone(), 1, Ok(std::time::SystemTime::UNIX_EPOCH));
        track.status = TrackStatus::Ok;
        session.tracks.insert(missing.clone(), track);
        session.custom_playlist.push(crate::model::Entry {
            entry_id: "e1".into(),
            track_id: missing.clone(),
        });
        let good = dir.path().join("good.json");
        std::fs::write(&good, serde_json::to_vec(&session).unwrap()).unwrap();
        let loaded = read_import(&good, &live).unwrap();
        let s = loaded.session.unwrap();
        assert_eq!(s.tracks[&missing].status, TrackStatus::Missing);
        assert!(loaded.notice.is_none());

        // Корень библиотеки, содержащий рабочий файл сессии, сбрасывается (D-23).
        session.library_root = Some(dir.path().to_string_lossy().into_owned());
        std::fs::write(&good, serde_json::to_vec(&session).unwrap()).unwrap();
        let loaded = read_import(&good, &live).unwrap();
        assert!(loaded.session.unwrap().library_root.is_none());
        assert!(loaded.notice.is_some());
    }
}
