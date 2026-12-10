//! Контракты сессии и файлов из ОС (SPEC §8.2, §9.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::model::{AppError, AppErrorCode, Entry, ExportStructure, Section, Track, TrackId};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub version: u32,
    pub created_at: String,
    pub set_name: String,
    pub library_root: Option<String>,
    pub tracks: BTreeMap<TrackId, Track>,
    pub custom_playlist: Vec<Entry>,
    pub sections: Vec<Section>,
    pub ui: SessionUi,
    pub settings: SessionSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionUi {
    pub library_panel_collapsed: bool,
    pub playlist_panel_collapsed: bool,
    pub library_panel_width: Option<u32>,
    pub playlist_panel_width: Option<u32>,
    pub expanded_folders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionSettings {
    pub volume: f64,
    pub audio_device: Option<String>,
    pub export_structure: ExportStructure,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionLoad {
    pub session: Option<Session>,
    pub notice: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExpandedPaths {
    pub tracks: Vec<Track>,
    pub skipped: u32,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[tauri_specta(event_name = "session:close-requested")]
pub struct SessionCloseRequested;

use crate::library::{meta, path, scan};
use crate::model::{TrackSource, TrackStatus};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::Manager;

#[derive(Default)]
pub struct SessionState {
    lock: Mutex<()>,
    path: Mutex<Option<PathBuf>>,
    pub ready: AtomicBool,
    pub allow_exit: AtomicBool,
}

fn error(message: impl std::fmt::Display) -> AppError {
    AppError::new(AppErrorCode::Io, format!("Ошибка сессии: {message}"))
}

fn session_path(app: &tauri::AppHandle, _root: Option<&str>) -> Result<PathBuf, AppError> {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable").is_file() {
                if _root.is_some_and(|r| inside(dir, Path::new(r))) {
                    return Err(error("portable-сессия находится внутри библиотеки"));
                }
                if tempfile::NamedTempFile::new_in(dir).is_ok() {
                    return Ok(dir.join("session.json"));
                }
            }
        }
    }
    let base = app.path().data_dir().map_err(error)?;
    Ok(base.join("DJ Set Builder").join("session.json"))
}

fn cached_path(
    state: &SessionState,
    app: &tauri::AppHandle,
    root: Option<&str>,
) -> Result<PathBuf, AppError> {
    let mut cached = state.path.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(path) = cached.as_ref() {
        return Ok(path.clone());
    }
    let path = session_path(app, root)?;
    *cached = Some(path.clone());
    Ok(path)
}

pub(crate) fn check_library_root(app: &tauri::AppHandle, root: &Path) -> Result<(), AppError> {
    let active_root = app.state::<crate::library::LibraryState>().active_root();
    let file = cached_path(&app.state::<SessionState>(), app, active_root.as_deref())?;
    validate_library_root(&file, root)
}

pub(crate) fn validate_library_root(file: &Path, root: &Path) -> Result<(), AppError> {
    if inside(file, root) {
        return Err(AppError::new(
            AppErrorCode::PermissionDenied,
            format!(
                "Внутри выбранной папки хранится файл сессии ({}). Выберите другую папку с музыкой.",
                file.display()
            ),
        ));
    }
    Ok(())
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_file_name("session.bak.json")
}

fn validate(s: &Session) -> bool {
    let mut ids = HashSet::new();
    let mut section_ids = HashSet::new();
    if s.version != 1
        || s.sections.len() != 5
        || !s.settings.volume.is_finite()
        || !(0.0..=1.0).contains(&s.settings.volume)
    {
        return false;
    }
    for section in &s.sections {
        if !section_ids.insert(format!("{:?}", section.id)) {
            return false;
        }
    }
    for (id, track) in &s.tracks {
        if id != &track.id
            || id != &track.path
            || !Path::new(id).is_absolute()
            || path::path_to_id(Path::new(id)).as_deref() != Some(id)
        {
            return false;
        }
    }
    for entry in s
        .custom_playlist
        .iter()
        .chain(s.sections.iter().flat_map(|x| &x.entries))
    {
        if entry.entry_id.is_empty()
            || !ids.insert(&entry.entry_id)
            || !s.tracks.contains_key(&entry.track_id)
        {
            return false;
        }
    }
    true
}

enum ReadResult {
    Missing,
    Invalid,
    Newer,
    Valid(Box<Session>),
}
fn read(path: &Path) -> Result<ReadResult, AppError> {
    let bytes = match fs::read(path) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ReadResult::Missing),
        Err(e) => return Err(error(e)),
    };
    let value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return Ok(ReadResult::Invalid),
    };
    if value
        .get("version")
        .and_then(|v| v.as_u64())
        .is_some_and(|v| v > 1)
    {
        return Ok(ReadResult::Newer);
    }
    match serde_json::from_value::<Session>(value) {
        Ok(s) if validate(&s) => Ok(ReadResult::Valid(Box::new(s))),
        _ => Ok(ReadResult::Invalid),
    }
}

fn quarantine(files: &[&Path]) -> Result<(), AppError> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    for &file in files {
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("session");
        fs::rename(
            file,
            file.with_file_name(format!("{stem}.corrupt-{stamp}.json")),
        )
        .map_err(error)?;
    }
    Ok(())
}

fn load(path: &Path) -> Result<SessionLoad, AppError> {
    let main = read(path)?;
    if matches!(main, ReadResult::Newer) {
        return Ok(SessionLoad {
            session: None,
            notice: Some(
                "Сессия создана более новой версией приложения; сохранение отключено".into(),
            ),
            read_only: true,
        });
    }

    let backup_path = backup_path(path);
    let backup = read(&backup_path);
    let newer_backup =
        "Резервная копия создана более новой версией приложения; сохранение отключено";
    let (mut session, mut notice, read_only) = match (main, backup) {
        (ReadResult::Valid(s), Ok(ReadResult::Newer)) => {
            (Some(*s), Some(newer_backup.into()), true)
        }
        (ReadResult::Valid(s), Ok(_)) => (Some(*s), None, false),
        (ReadResult::Valid(s), Err(err)) => (
            Some(*s),
            Some(format!(
                "Резервная копия недоступна; сохранение отключено: {}",
                err.message
            )),
            true,
        ),
        (_, Ok(ReadResult::Valid(s))) => (
            Some(*s),
            Some("Сессия восстановлена из резервной копии".into()),
            false,
        ),
        (_, Ok(ReadResult::Newer)) => (None, Some(newer_backup.into()), true),
        (_, Err(err)) => return Err(err),
        (main, Ok(backup)) => {
            let files: Vec<_> = [(main, path), (backup, backup_path.as_path())]
                .into_iter()
                .filter_map(|(result, file)| matches!(result, ReadResult::Invalid).then_some(file))
                .collect();
            if files.is_empty() {
                (None, None, false)
            } else {
                quarantine(&files)?;
                (
                    None,
                    Some(
                        "Не удалось восстановить повреждённую сессию; создана пустая сессия".into(),
                    ),
                    false,
                )
            }
        }
    };
    if let Some(session) = &mut session {
        if session
            .library_root
            .as_deref()
            .is_some_and(|root| inside(path, Path::new(root)))
        {
            session.library_root = None;
            session.ui.expanded_folders.clear();
            let message = "Сохранённая папка библиотеки содержит файл сессии. Выберите другую папку с музыкой.";
            notice = Some(match notice {
                Some(previous) => format!("{previous} {message}"),
                None => message.into(),
            });
        }
        for track in session.tracks.values_mut() {
            track.status = if Path::new(&track.path).is_file() {
                TrackStatus::Ok
            } else {
                TrackStatus::Missing
            };
        }
    }
    Ok(SessionLoad {
        session,
        notice,
        read_only,
    })
}

// Сравниваем и лексически, и через реальные существующие предки, чтобы ссылки не обходили NFR-06.
fn resolved(path: &Path) -> PathBuf {
    let path = path::normalize_path(path);
    let mut parent = path.as_path();
    while !parent.exists() {
        if let Some(p) = parent.parent() {
            parent = p;
        } else {
            break;
        }
    }
    match fs::canonicalize(parent) {
        Ok(p) => p.join(path.strip_prefix(parent).unwrap_or(Path::new(""))),
        Err(_) => path,
    }
}
fn inside(path: &Path, root: &Path) -> bool {
    if path::is_same_or_under(path, root) {
        return true;
    }
    let a = path::normalize_path(path);
    let b = path::normalize_path(root);
    let ra = resolved(&a);
    let rb = resolved(&b);
    #[cfg(windows)]
    {
        let starts = |x: &Path, y: &Path| {
            x.to_string_lossy().to_lowercase().starts_with(&format!(
                "{}\\",
                y.to_string_lossy().trim_end_matches('\\').to_lowercase()
            )) || x
                .to_string_lossy()
                .eq_ignore_ascii_case(&y.to_string_lossy())
        };
        starts(&a, &b) || starts(&ra, &rb)
    }
    #[cfg(not(windows))]
    {
        a.starts_with(&b) || ra.starts_with(&rb)
    }
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    let dir = path
        .parent()
        .ok_or_else(|| error("неизвестная папка сессии"))?;
    fs::create_dir_all(dir).map_err(error)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(error)?;
    tmp.write_all(bytes)
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(error)?;
    tmp.persist(path).map_err(|e| error(e.error))?;
    Ok(())
}
fn save(path: &Path, session: &Session) -> Result<(), AppError> {
    if !validate(session) {
        return Err(error("некорректная структура сессии"));
    }
    if session
        .library_root
        .as_deref()
        .is_some_and(|root| inside(path, Path::new(root)))
    {
        return Err(error("файл сессии находится внутри библиотеки"));
    }
    if matches!(read(&backup_path(path))?, ReadResult::Newer) {
        return Err(error(
            "резервная копия создана более новой версией; запись запрещена",
        ));
    }
    match read(path)? {
        ReadResult::Newer => {
            return Err(error(
                "сессия создана более новой версией; запись запрещена",
            ))
        }
        ReadResult::Valid(_) => {
            let bytes = fs::read(path).map_err(error)?;
            atomic_write(&backup_path(path), &bytes)?;
        }
        ReadResult::Missing | ReadResult::Invalid => {
            if matches!(read(&backup_path(path))?, ReadResult::Newer) {
                return Err(error(
                    "резервная копия создана более новой версией; запись запрещена",
                ));
            }
        }
    }
    let bytes = serde_json::to_vec_pretty(session).map_err(error)?;
    atomic_write(path, &bytes)
}

fn expand(paths: Vec<String>) -> ExpandedPaths {
    let mut tracks = Vec::new();
    let mut skipped: u32 = 0;
    for input in paths {
        for entry in walkdir::WalkDir::new(input)
            .follow_links(false)
            .sort_by_file_name()
        {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => {
                    skipped = skipped.saturating_add(1);
                    continue;
                }
            };
            if entry.file_type().is_dir() {
                continue;
            }
            if !entry.file_type().is_file() || !scan::is_supported_ext(entry.path()) {
                skipped = skipped.saturating_add(1);
                continue;
            }
            let Some(id) = path::path_to_id(entry.path()) else {
                skipped = skipped.saturating_add(1);
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                skipped = skipped.saturating_add(1);
                continue;
            };
            let mut track = scan::make_track(id, metadata.len(), metadata.modified());
            track.source = TrackSource::External;
            tracks.push(meta::with_tags(&track).unwrap_or(track));
        }
    }
    ExpandedPaths { tracks, skipped }
}

#[tauri::command]
pub async fn expand_paths(paths: Vec<String>) -> Result<ExpandedPaths, AppError> {
    tauri::async_runtime::spawn_blocking(move || expand(paths))
        .await
        .map_err(error)
}

#[tauri::command]
pub async fn session_load(app: tauri::AppHandle) -> Result<SessionLoad, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<SessionState>();
        let _guard = state.lock.lock().unwrap_or_else(|e| e.into_inner());
        state.ready.store(true, Ordering::Release);
        let root = app.state::<crate::library::LibraryState>().active_root();
        let file = cached_path(&state, &app, root.as_deref())?;
        if root.as_deref().is_some_and(|r| inside(&file, Path::new(r))) {
            return Err(error("файл сессии находится внутри библиотеки"));
        }
        load(&file)
    })
    .await
    .map_err(error)?
}

#[tauri::command]
pub async fn session_save(app: tauri::AppHandle, session: Session) -> Result<(), AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<SessionState>();
        let _guard = state.lock.lock().unwrap_or_else(|e| e.into_inner());
        let root = app.state::<crate::library::LibraryState>().active_root();
        let file = cached_path(
            &state,
            &app,
            root.as_deref().or(session.library_root.as_deref()),
        )?;
        if root.as_deref().is_some_and(|r| inside(&file, Path::new(r))) {
            return Err(error("файл сессии находится внутри библиотеки"));
        }
        save(&file, &session)
    })
    .await
    .map_err(error)?
}

#[tauri::command]
pub async fn session_close(
    app: tauri::AppHandle,
    session: Option<Session>,
) -> Result<(), AppError> {
    if let Some(session) = session {
        session_save(app.clone(), session).await?;
    } else {
        let other = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = other.state::<SessionState>();
            let _guard = state.lock.lock().unwrap_or_else(|e| e.into_inner());
        })
        .await
        .map_err(error)?;
    }
    app.state::<SessionState>()
        .allow_exit
        .store(true, Ordering::Release);
    if let Some(window) = app.get_webview_window("main") {
        if let Err(e) = window.destroy() {
            app.state::<SessionState>()
                .allow_exit
                .store(false, Ordering::Release);
            return Err(error(e));
        }
    } else {
        app.exit(0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ExportStructure, SectionId};

    fn sample() -> Session {
        Session {
            version: 1,
            created_at: "2026-12-10T00:00:00Z".into(),
            set_name: "Тест".into(),
            library_root: None,
            tracks: BTreeMap::new(),
            custom_playlist: vec![],
            sections: [
                SectionId::Flowing,
                SectionId::Staccato,
                SectionId::Chaos,
                SectionId::Lyrical,
                SectionId::Stillness,
            ]
            .into_iter()
            .map(|id| Section {
                id,
                name: "Тест".into(),
                color: "#ffffff".into(),
                collapsed: false,
                entries: vec![],
            })
            .collect(),
            ui: SessionUi {
                library_panel_collapsed: false,
                playlist_panel_collapsed: false,
                library_panel_width: None,
                playlist_panel_width: None,
                expanded_folders: vec![],
            },
            settings: SessionSettings {
                volume: 0.9,
                audio_device: None,
                export_structure: ExportStructure::Both,
            },
        }
    }

    #[test]
    fn save_recover_and_preserve_new_version() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let mut s = sample();
        save(&file, &s).unwrap();
        s.set_name = "Новое".into();
        save(&file, &s).unwrap();
        fs::write(&file, b"broken").unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(loaded.session.unwrap().set_name, "Тест");
        assert!(loaded.notice.is_some());
        fs::write(&file, b"{\"version\":99}").unwrap();
        assert!(load(&file).unwrap().read_only);
        assert!(save(&file, &s).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"{\"version\":99}");
        fs::write(&file, serde_json::to_vec(&s).unwrap()).unwrap();
        fs::write(backup_path(&file), b"{\"version\":99}").unwrap();
        assert!(load(&file).unwrap().read_only);
        assert!(save(&file, &s).is_err());
        assert_eq!(fs::read(backup_path(&file)).unwrap(), b"{\"version\":99}");
    }

    #[test]
    fn valid_main_survives_unreadable_backup() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let session = sample();
        save(&file, &session).unwrap();
        fs::create_dir(backup_path(&file)).unwrap();
        let loaded = load(&file).unwrap();
        assert_eq!(loaded.session.unwrap().set_name, session.set_name);
        assert!(loaded.read_only);
        assert!(loaded.notice.is_some());
        assert!(save(&file, &session).is_err());
        assert!(backup_path(&file).is_dir());
    }

    #[test]
    fn invalid_references_and_library_write_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let mut s = sample();
        s.library_root = Some(dir.path().to_string_lossy().into_owned());
        assert!(save(&file, &s).is_err());
        assert!(!file.exists());
        s.library_root = None;
        s.custom_playlist.push(Entry {
            entry_id: "1".into(),
            track_id: "/missing.mp3".into(),
        });
        assert!(save(&file, &s).is_err());
    }

    #[test]
    fn legacy_conflicting_root_is_cleared_and_session_can_be_saved_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let mut previous = sample();
        previous.library_root = Some(dir.path().to_string_lossy().into_owned());
        previous.ui.expanded_folders = vec!["Раскрытая папка".into()];
        let old_bytes = serde_json::to_vec(&previous).unwrap();
        fs::write(&file, &old_bytes).unwrap();

        let restored = load(&file).unwrap();
        assert!(restored.notice.unwrap().contains("содержит файл сессии"));
        assert!(!restored.read_only);
        let mut session = restored.session.unwrap();
        assert!(session.library_root.is_none());
        assert!(session.ui.expanded_folders.is_empty());
        assert_eq!(session.set_name, previous.set_name);

        session.set_name = "Следующий сет".into();
        save(&file, &session).unwrap();
        assert_eq!(fs::read(backup_path(&file)).unwrap(), old_bytes);
        assert_eq!(
            load(&file).unwrap().session.unwrap().set_name,
            session.set_name
        );
    }

    #[test]
    fn expand_preserves_input_order_and_counts_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Музыка");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("а.mp3"), b"not audio").unwrap();
        fs::write(sub.join("б.txt"), b"").unwrap();
        let last = dir.path().join("last.wav");
        fs::write(&last, b"not audio").unwrap();
        let out = expand(vec![
            sub.to_string_lossy().into_owned(),
            last.to_string_lossy().into_owned(),
        ]);
        assert_eq!(out.tracks.len(), 2);
        assert!(out.tracks[0].path.ends_with("а.mp3"));
        assert!(out.tracks[1].path.ends_with("last.wav"));
        assert_eq!(out.skipped, 1);
    }
}
