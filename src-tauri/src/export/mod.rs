//! Экспорт M3U8 (EXP-01…07, EXP-10/11).
use crate::model::{AppError, AppErrorCode, ExportStructure, Section, Track, TrackId, TrackStatus};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::{
    collections::BTreeMap,
    fs::{self},
    io::Write,
    path::{Path, PathBuf},
};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub directory: String,
    pub library_root: Option<String>,
    pub set_name: String,
    pub structure: ExportStructure,
    pub sections: Vec<Section>,
    pub tracks: BTreeMap<TrackId, Track>,
    pub overwrite: bool,
}
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub written: Vec<String>,
    pub conflicts: Vec<String>,
    pub skipped: u32,
}
fn error(message: impl Into<String>) -> AppError {
    AppError::new(AppErrorCode::Io, message)
}
fn clean_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    let s = s.trim_end_matches([' ', '.']);
    let s = if s.is_empty() { "Set" } else { s };
    let stem = s.split('.').next().unwrap_or(s).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        let split = s.find('.').unwrap_or(s.len());
        let mut result = format!("{}_{}", &s[..split], &s[split..]);
        if result.chars().count() > 100 {
            result = result.chars().take(100).collect();
        }
        result.trim_end_matches([' ', '.']).to_owned()
    } else {
        s.to_owned()
    }
}
fn regular_target(path: &Path) -> Result<bool, AppError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => Err(error(format!(
            "Недопустимый файл назначения: {}",
            path.display()
        ))),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(error(e.to_string())),
    }
}
fn render(tracks: &[&Track]) -> String {
    let nl = if cfg!(windows) { "\r\n" } else { "\n" };
    let mut out = format!("#EXTM3U{nl}");
    for t in tracks {
        let title = t
            .title
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                Path::new(&t.path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
            });
        let label = match t.artist.as_deref().filter(|s| !s.is_empty()) {
            Some(a) => format!("{a} - {title}"),
            None => title.to_owned(),
        };
        let label = label.replace(['\r', '\n'], " ");
        let duration = t
            .duration
            .filter(|d| d.is_finite() && *d >= 0.0)
            .map_or(-1, |d| d.round() as i64);
        out.push_str(&format!("#EXTINF:{duration},{label}{nl}{}{nl}", t.path));
    }
    out
}
// Разрешаем недоступный корень через ближайшего существующего предка. Ошибки,
// отличные от отсутствия пути, нельзя считать доказательством безопасности.
fn resolve_root(root: &str) -> Result<PathBuf, AppError> {
    use std::path::Component;
    let input = Path::new(root);
    if !input.is_absolute() {
        return Err(error("Путь библиотеки должен быть абсолютным"));
    }
    let mut normalized = PathBuf::new();
    for component in input.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(error("Недопустимый путь библиотеки"));
                }
            }
            part => normalized.push(part.as_os_str()),
        }
    }
    let mut ancestor = normalized.as_path();
    let mut suffix = Vec::new();
    loop {
        match fs::canonicalize(ancestor) {
            Ok(mut resolved) => {
                for part in suffix.iter().rev() {
                    resolved.push(part);
                }
                return Ok(resolved);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if fs::symlink_metadata(ancestor).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(error("Недоступная ссылка в пути библиотеки"));
                }
                let part = ancestor
                    .file_name()
                    .ok_or_else(|| error("Не удалось проверить папку библиотеки"))?;
                suffix.push(part.to_os_string());
                ancestor = ancestor
                    .parent()
                    .ok_or_else(|| error("Не удалось проверить папку библиотеки"))?;
            }
            Err(e) => return Err(error(format!("Не удалось проверить папку библиотеки: {e}"))),
        }
    }
}
fn inside(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        path.to_string_lossy().to_lowercase().starts_with(&format!(
            "{}\\",
            root.to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_lowercase()
        )) || path
            .to_string_lossy()
            .eq_ignore_ascii_case(&root.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}
fn export(req: ExportRequest, active_root: Option<String>) -> Result<ExportReport, AppError> {
    let dir = fs::canonicalize(&req.directory)
        .map_err(|e| error(format!("Не удалось открыть папку экспорта: {e}")))?;
    if !dir.is_dir() {
        return Err(error("Путь экспорта не является папкой"));
    }
    let roots = [req.library_root.as_ref(), active_root.as_ref()]
        .into_iter()
        .flatten()
        .map(|root| resolve_root(root))
        .collect::<Result<Vec<_>, _>>()?;
    if roots.iter().any(|root| inside(&dir, root)) {
        return Err(error("Нельзя сохранять в папку библиотеки"));
    }
    let name = clean_name(&req.set_name);
    let mut skipped = 0u32;
    let mut all = Vec::new();
    let mut groups = Vec::new();
    for (index, section) in req.sections.iter().enumerate() {
        let mut group = Vec::new();
        for entry in &section.entries {
            match req.tracks.get(&entry.track_id) {
                Some(t)
                    if t.status == TrackStatus::Ok
                        && Path::new(&t.path).is_absolute()
                        && !t.path.contains(['\n', '\r'])
                        && Path::new(&t.path).is_file() =>
                {
                    group.push(t);
                    all.push(t);
                }
                _ => skipped = skipped.saturating_add(1),
            }
        }
        if !group.is_empty() {
            groups.push((index, section, group));
        }
    }
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    if matches!(req.structure, ExportStructure::Full | ExportStructure::Both) {
        files.push((dir.join(format!("{name}.m3u8")), render(&all)));
    }
    if matches!(
        req.structure,
        ExportStructure::Sections | ExportStructure::Both
    ) && !groups.is_empty()
    {
        let folder = dir.join(&name);
        if roots.iter().any(|root| inside(&folder, root)) {
            return Err(error("Нельзя сохранять в папку библиотеки"));
        }
        match fs::symlink_metadata(&folder) {
            Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                return Err(error("Папка секций не является обычной папкой"))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(error(e.to_string())),
        }
        for (index, section, group) in groups {
            files.push((
                folder.join(format!("{} {}.m3u8", index + 1, clean_name(&section.name))),
                render(&group),
            ));
        }
    }
    let mut conflicts = Vec::new();
    for (path, _) in &files {
        if regular_target(path)? {
            conflicts.push(path.to_string_lossy().into_owned());
        }
    }
    if !req.overwrite && !conflicts.is_empty() {
        return Ok(ExportReport {
            written: vec![],
            conflicts,
            skipped,
        });
    }
    let mut written = Vec::new();
    for (path, content) in files {
        let parent = path
            .parent()
            .ok_or_else(|| error("Недопустимый путь экспорта"))?;
        if parent != dir {
            fs::create_dir_all(parent).map_err(|e| error(e.to_string()))?;
            let canonical = fs::canonicalize(parent).map_err(|e| error(e.to_string()))?;
            if canonical != parent {
                return Err(error("Недопустимая ссылка в папке экспорта"));
            }
        }
        let mut temporary = tempfile::NamedTempFile::new_in(parent)
            .map_err(|e| error(format!("Не удалось подготовить {}: {e}", path.display())))?;
        temporary
            .write_all(content.as_bytes())
            .map_err(|e| error(e.to_string()))?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|e| error(e.to_string()))?;
        // Повторная проверка не разыменовывает конечную ссылку. persist заменяет
        // запись каталога, не изменяя содержимое файла с жёсткими ссылками.
        regular_target(&path)?;
        let result = if req.overwrite {
            temporary.persist(&path)
        } else {
            temporary.persist_noclobber(&path)
        };
        result.map_err(|e| {
            error(format!(
                "Не удалось записать {}: {}",
                path.display(),
                e.error
            ))
        })?;
        written.push(path.to_string_lossy().into_owned());
    }
    Ok(ExportReport {
        written,
        conflicts: vec![],
        skipped,
    })
}
#[tauri::command]
pub async fn pick_export_directory(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file();
    let window = app.get_webview_window("main");
    if let Some(w) = window.as_ref() {
        dialog = dialog.set_parent(w);
    }
    dialog.pick_folder(move |p| {
        let _ = tx.send(p);
    });
    let picked = rx
        .await
        .map_err(|_| error("Диалог выбора папки закрылся с ошибкой"))?;
    picked
        .map(|p| {
            p.into_path()
                .map(|p| p.to_string_lossy().into_owned())
                .map_err(|e| error(e.to_string()))
        })
        .transpose()
}
#[tauri::command]
pub async fn export_set(
    app: tauri::AppHandle,
    req: ExportRequest,
) -> Result<ExportReport, AppError> {
    let active_root = app.state::<crate::library::LibraryState>().active_root();
    tauri::async_runtime::spawn_blocking(move || export(req, active_root))
        .await
        .map_err(|e| error(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Entry, SectionId, TrackSource};

    fn fixture(root: &Path) -> ExportRequest {
        let path = root.join("музыка.mp3");
        fs::write(&path, b"test").unwrap();
        let track = Track {
            id: "a".into(),
            path: path.to_string_lossy().into(),
            size: 4,
            mtime: 0,
            source: TrackSource::External,
            title: Some("Название".into()),
            artist: Some("Артист".into()),
            duration: Some(12.0),
            bpm: None,
            key: None,
            status: TrackStatus::Ok,
        };
        let section = Section {
            id: SectionId::Flowing,
            name: "Flowing".into(),
            color: "red".into(),
            collapsed: false,
            entries: vec![
                Entry {
                    entry_id: "1".into(),
                    track_id: "a".into(),
                },
                Entry {
                    entry_id: "2".into(),
                    track_id: "a".into(),
                },
                Entry {
                    entry_id: "3".into(),
                    track_id: "missing".into(),
                },
            ],
        };
        ExportRequest {
            directory: root.to_string_lossy().into(),
            library_root: None,
            set_name: "Сет".into(),
            structure: ExportStructure::Both,
            sections: vec![section],
            tracks: BTreeMap::from([("a".into(), track)]),
            overwrite: false,
        }
    }
    #[test]
    fn writes_unicode_duplicates_and_requires_overwrite() {
        let temp = tempfile::tempdir().unwrap();
        let req = fixture(temp.path());
        let result = export(req.clone(), None).unwrap();
        assert_eq!(result.written.len(), 2);
        assert_eq!(result.skipped, 1);
        let content = fs::read_to_string(temp.path().join("Сет.m3u8")).unwrap();
        assert_eq!(content.matches("Артист - Название").count(), 2);
        let report = export(req.clone(), None).unwrap();
        assert_eq!(report.conflicts.len(), 2);
        assert!(report.written.is_empty());
        assert_eq!(
            fs::read_to_string(temp.path().join("Сет.m3u8")).unwrap(),
            content
        );
        let mut overwrite = req;
        overwrite.overwrite = true;
        assert_eq!(export(overwrite, None).unwrap().written.len(), 2);
    }
    #[test]
    fn forbids_library_and_nested_library_folder() {
        let temp = tempfile::tempdir().unwrap();
        let req = fixture(temp.path());
        assert!(export(req.clone(), Some(temp.path().to_string_lossy().into())).is_err());
        let library = temp.path().join("Сет");
        fs::create_dir(&library).unwrap();
        assert!(export(req, Some(library.to_string_lossy().into())).is_err());
    }
    #[test]
    fn cleans_windows_names() {
        assert_eq!(clean_name("CON.txt"), "CON_.txt");
        assert_eq!(
            clean_name(&format!("CON.{}", "x".repeat(110)))
                .chars()
                .count(),
            100
        );
        assert_eq!(clean_name("a/b: ."), "a_b_");
        assert_eq!(clean_name("..."), "Set");
    }
    #[test]
    fn unavailable_library_allows_external_destination_but_blocks_nested() {
        let temp = tempfile::tempdir().unwrap();
        let req = fixture(temp.path());
        let absent = temp.path().join("отключена").join("музыка");
        assert!(export(req.clone(), Some(absent.to_string_lossy().into())).is_ok());
        let nested = temp.path().join("Сет");
        fs::remove_dir_all(&nested).unwrap();
        let missing_root = nested.join("..hidden");
        let mut req2 = req;
        req2.overwrite = true;
        // Путь секции равен отсутствующему корню: писать в него запрещено.
        assert!(export(req2, Some(nested.to_string_lossy().into())).is_err());
        assert!(!missing_root.exists());
    }
    #[cfg(unix)]
    #[test]
    fn overwrite_replaces_hardlink_without_modifying_other_file() {
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        req.structure = ExportStructure::Full;
        let original = temp.path().join("оригинал");
        fs::write(&original, b"unchanged").unwrap();
        fs::hard_link(&original, temp.path().join("Сет.m3u8")).unwrap();
        req.overwrite = true;
        export(req, None).unwrap();
        assert_eq!(fs::read(original).unwrap(), b"unchanged");
    }
    #[cfg(unix)]
    #[test]
    fn rejects_target_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        req.structure = ExportStructure::Full;
        req.overwrite = true;
        let target = temp.path().join("оригинал");
        fs::write(&target, b"unchanged").unwrap();
        std::os::unix::fs::symlink(&target, temp.path().join("Сет.m3u8")).unwrap();
        assert!(export(req, None).is_err());
        assert_eq!(fs::read(target).unwrap(), b"unchanged");
    }
    #[cfg(unix)]
    #[test]
    fn rejects_symlink_folder() {
        let temp = tempfile::tempdir().unwrap();
        let req = fixture(temp.path());
        std::os::unix::fs::symlink(temp.path(), temp.path().join("Сет")).unwrap();
        assert!(export(req, None).is_err());
    }
}
