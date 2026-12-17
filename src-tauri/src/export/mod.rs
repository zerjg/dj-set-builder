//! Экспорт M3U и M3U8 (EXP-01…07, EXP-10…12).
use crate::library::path::{is_same_or_under, path_to_id};
use crate::model::{AppError, AppErrorCode, ExportStructure, Section, Track, TrackId, TrackStatus};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

#[derive(Debug, Clone, Copy, Default, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    M3u,
    #[default]
    M3u8,
}

impl ExportFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::M3u => "m3u",
            Self::M3u8 => "m3u8",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub directory: String,
    pub library_root: Option<String>,
    pub set_name: String,
    #[serde(default)]
    pub format: ExportFormat,
    pub structure: ExportStructure,
    pub sections: Vec<Section>,
    pub tracks: BTreeMap<TrackId, Track>,
    pub overwrite: bool,
    #[serde(default)]
    pub with_tracks: bool,
    pub relative_paths: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub written: Vec<String>,
    pub conflicts: Vec<String>,
    pub skipped: u32,
    pub copied_tracks: u32,
}

type SectionTracks<'a> = (usize, &'a Section, Vec<&'a Track>);

fn error(message: impl Into<String>) -> AppError {
    AppError::new(AppErrorCode::Io, message)
}
/// EXP-02: предел длины имени в символах.
const NAME_MAX_CHARS: usize = 100;
/// EXP-02: предел длины имени в байтах UTF-8 после разложения (NFD). macOS хранит имена в NFD
/// с пределом 255 байт: кириллица «й» занимает там 4 байта. Запас — на префикс секции, суффикс и расширение.
const NAME_MAX_NFD_BYTES: usize = 200;

/// Обрезка по символам и по байтам в NFD, без разрыва символа.
fn truncate_name(s: &str) -> String {
    use unicode_normalization::char::decompose_canonical;
    let mut bytes = 0;
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        let mut len = 0;
        decompose_canonical(c, |d| len += d.len_utf8());
        if i >= NAME_MAX_CHARS || bytes + len > NAME_MAX_NFD_BYTES {
            break;
        }
        bytes += len;
        out.push(c);
    }
    out
}

pub(crate) fn clean_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = truncate_name(&s);
    let s = s.trim_end_matches([' ', '.']);
    let s = if s.is_empty() { "Set" } else { s };
    let stem = s.split('.').next().unwrap_or(s).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        let split = s.find('.').unwrap_or(s.len());
        let result = truncate_name(&format!("{}_{}", &s[..split], &s[split..]));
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
fn render<'a>(tracks: impl IntoIterator<Item = (&'a Track, &'a str)>) -> String {
    let nl = if cfg!(windows) { "\r\n" } else { "\n" };
    let mut out = format!("#EXTM3U{nl}");
    for (t, playlist_path) in tracks {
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
        out.push_str(&format!(
            "#EXTINF:{duration},{label}{nl}{playlist_path}{nl}"
        ));
    }
    out
}

fn render_original(tracks: &[&Track]) -> String {
    render(tracks.iter().map(|&track| (track, track.path.as_str())))
}

fn short_component(name: &str) -> String {
    let clean = clean_name(name);
    let boundary = clean.char_indices().find(|(index, _)| *index > 140);
    match boundary {
        Some((index, _)) => clean[..index].trim_end_matches([' ', '.']).to_owned(),
        None => clean,
    }
}

fn export_with_tracks(
    dir: &Path,
    name: &str,
    req: &ExportRequest,
    all: &[&Track],
    groups: &[SectionTracks<'_>],
    skipped: u32,
) -> Result<ExportReport, AppError> {
    let structure = req.structure;
    let extension = req.format.extension();
    let relative_paths = req
        .relative_paths
        .unwrap_or(matches!(req.format, ExportFormat::M3u8));
    if structure == ExportStructure::Sections && groups.is_empty() {
        return Ok(ExportReport {
            written: vec![],
            conflicts: vec![],
            skipped,
            copied_tracks: 0,
        });
    }
    let name = short_component(name);
    let package = tempfile::Builder::new()
        .prefix(&format!("{name} - "))
        .tempdir_in(dir)
        .map_err(|e| error(format!("Не удалось создать папку экспорта: {e}")))?;
    let mut copies = Vec::with_capacity(all.len());
    if !all.is_empty() {
        let tracks = package.path().join("Tracks");
        fs::create_dir(&tracks).map_err(|e| error(e.to_string()))?;
        for (index, track) in all.iter().enumerate() {
            let source = Path::new(&track.path);
            let stem = short_component(
                source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Track"),
            );
            let extension = source
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            let file = format!("{:04} {stem}.{extension}", index + 1);
            let destination = tracks.join(&file);
            let playlist_path = if relative_paths {
                format!("Tracks/{file}")
            } else {
                path_to_id(&destination)
                    .filter(|path| !path.contains(['\n', '\r']))
                    .ok_or_else(|| {
                        error(format!(
                            "Недопустимый путь к копии трека: {}",
                            destination.display()
                        ))
                    })?
            };
            File::open(source)
                .and_then(|mut source| {
                    std::io::copy(&mut source, &mut File::create_new(destination)?)
                })
                .map_err(|e| error(format!("Не удалось скопировать {}: {e}", source.display())))?;
            copies.push(playlist_path);
        }
    }
    let mut playlists = Vec::new();
    if matches!(structure, ExportStructure::Full | ExportStructure::Both) {
        playlists.push((
            format!("Весь сет.{extension}"),
            render(all.iter().copied().zip(copies.iter().map(String::as_str))),
        ));
    }
    if matches!(structure, ExportStructure::Sections | ExportStructure::Both) {
        // Секции идут в том же порядке, что и записи общего плейлиста.
        let mut paths = copies.iter().map(String::as_str);
        for (index, section, group) in groups {
            playlists.push((
                // Номер секции — её индекс, нумерация с 0 (SPEC §5.3, EXP-03).
                format!("{index} {}.{extension}", short_component(&section.name)),
                render(group.iter().copied().zip(paths.by_ref())),
            ));
        }
    }
    let mut written = Vec::new();
    for (file, content) in playlists {
        let path = package.path().join(file);
        File::create_new(&path)
            .and_then(|mut file| file.write_all(content.as_bytes()))
            .map_err(|e| error(format!("Не удалось записать {}: {e}", path.display())))?;
        written.push(path.to_string_lossy().into_owned());
    }
    let _ = package.keep();
    Ok(ExportReport {
        written,
        conflicts: vec![],
        skipped,
        copied_tracks: copies.len().try_into().unwrap_or(u32::MAX),
    })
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
    if roots.iter().any(|root| is_same_or_under(&dir, root)) {
        return Err(error("Нельзя сохранять в папку библиотеки"));
    }
    let name = clean_name(&req.set_name);
    let mut skipped = 0u32;
    let mut all = Vec::new();
    let mut groups: Vec<SectionTracks<'_>> = Vec::new();
    for (index, section) in req.sections.iter().enumerate() {
        let mut group = Vec::new();
        for entry in &section.entries {
            match req.tracks.get(&entry.track_id) {
                Some(t)
                    if t.status == TrackStatus::Ok
                        && Path::new(&t.path).is_absolute()
                        && !t.path.contains(['\n', '\r'])
                        && (!req.with_tracks
                            || crate::library::scan::is_supported_ext(Path::new(&t.path)))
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
    if req.with_tracks {
        return export_with_tracks(&dir, &name, &req, &all, &groups, skipped);
    }
    let extension = req.format.extension();
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    if matches!(req.structure, ExportStructure::Full | ExportStructure::Both) {
        files.push((
            dir.join(format!("{name}.{extension}")),
            render_original(&all),
        ));
    }
    if matches!(
        req.structure,
        ExportStructure::Sections | ExportStructure::Both
    ) && !groups.is_empty()
    {
        let folder = dir.join(&name);
        if roots.iter().any(|root| is_same_or_under(&folder, root)) {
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
                folder.join(format!("{index} {}.{extension}", clean_name(&section.name))),
                render_original(&group),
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
            copied_tracks: 0,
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
        copied_tracks: 0,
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
/// Что показывает кнопка «Показать в Finder/Explorer» после последнего экспорта (EXP-07).
#[derive(Default)]
pub struct ExportState {
    last: std::sync::Mutex<Option<PathBuf>>,
}

impl ExportState {
    fn set(&self, target: Option<PathBuf>) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = target;
    }
    fn get(&self) -> Option<PathBuf> {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// EXP-07: общий плейлист, если он записан прямо в выбранную папку; иначе папка с плейлистами
/// (папка секций или папка экспорта с копиями).
fn reveal_target(directory: &Path, written: &[String]) -> Option<PathBuf> {
    let first = Path::new(written.first()?);
    let parent = first.parent()?;
    // Без префикса `\\?\` от canonicalize на Windows (D-17): Explorer не разбирает его в `/select`.
    Some(crate::library::path::normalize_path(
        if parent == directory { first } else { parent },
    ))
}

#[tauri::command]
pub async fn export_set(
    app: tauri::AppHandle,
    req: ExportRequest,
) -> Result<ExportReport, AppError> {
    let active_root = app.state::<crate::library::LibraryState>().active_root();
    let (report, target) = tauri::async_runtime::spawn_blocking(move || {
        let directory = fs::canonicalize(&req.directory).ok();
        let report = export(req, active_root)?;
        let target = directory.and_then(|dir| reveal_target(&dir, &report.written));
        Ok::<_, AppError>((report, target))
    })
    .await
    .map_err(|e| error(e.to_string()))??;
    if report.conflicts.is_empty() {
        app.state::<ExportState>().set(target);
    }
    Ok(report)
}

/// EXP-07: показать результат последнего экспорта в Finder/Explorer.
#[tauri::command]
pub async fn export_reveal(app: tauri::AppHandle) -> Result<(), AppError> {
    let target = app
        .state::<ExportState>()
        .get()
        .ok_or_else(|| AppError::new(AppErrorCode::NotFound, "Экспорт ещё не выполнялся"))?;
    tauri::async_runtime::spawn_blocking(move || {
        if !target.exists() {
            return Err(AppError::new(
                AppErrorCode::NotFound,
                format!("Файлы экспорта не найдены: {}", target.display()),
            ));
        }
        crate::reveal::reveal(crate::reveal::Reveal::Select(&target))
    })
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
            id: SectionId::Opening,
            name: "Opening".into(),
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
            format: ExportFormat::M3u8,
            structure: ExportStructure::Both,
            // Как в UI: все секции по порядку §5.3, пустая Welcome не экспортируется.
            sections: vec![
                Section {
                    id: SectionId::Welcome,
                    name: "Welcome".into(),
                    color: "red".into(),
                    collapsed: false,
                    entries: vec![],
                },
                section,
            ],
            tracks: BTreeMap::from([("a".into(), track)]),
            overwrite: false,
            with_tracks: false,
            relative_paths: None,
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
        // Номер секции в имени — её индекс, с 0 (EXP-03).
        assert!(temp.path().join("Сет").join("1 Opening.m3u8").is_file());
        assert!(!temp.path().join("Сет").join("0 Welcome.m3u8").exists());
        assert_eq!(
            content
                .lines()
                .filter(|line| !line.starts_with('#'))
                .collect::<Vec<_>>(),
            [req.tracks["a"].path.as_str(); 2],
        );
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
    fn m3u_uses_the_same_utf8_content_and_its_own_extension() {
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        export(req.clone(), None).unwrap();
        req.format = ExportFormat::M3u;
        let report = export(req, None).unwrap();
        assert_eq!(report.written.len(), 2);
        assert!(report.conflicts.is_empty());
        for playlist in report.written {
            let path = Path::new(&playlist);
            assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("m3u"));
            let contents = fs::read_to_string(path).unwrap();
            assert!(contents.contains("Артист - Название"));
            assert_eq!(
                contents,
                fs::read_to_string(path.with_extension("m3u8")).unwrap()
            );
        }
    }

    #[test]
    fn exports_movable_bundle_with_distinct_paths_for_repeated_entries() {
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        req.with_tracks = true;
        req.format = ExportFormat::M3u;
        req.relative_paths = Some(true);
        let original = temp.path().join("музыка.mp3");
        let other_dir = temp.path().join("ещё");
        fs::create_dir(&other_dir).unwrap();
        let other = other_dir.join("музыка.mp3");
        fs::write(&other, b"other").unwrap();
        let mut second = req.tracks["a"].clone();
        second.id = "b".into();
        second.path = other.to_string_lossy().into_owned();
        req.tracks.insert("b".into(), second);
        req.sections[1].entries.push(Entry {
            entry_id: "4".into(),
            track_id: "b".into(),
        });
        req.sections.push(Section {
            id: SectionId::WarmUp,
            name: "Warm-up".into(),
            color: "red".into(),
            collapsed: false,
            entries: vec![Entry {
                entry_id: "5".into(),
                track_id: "a".into(),
            }],
        });

        assert!(export(req.clone(), Some(req.directory.clone())).is_err());
        let report = export(req.clone(), None).unwrap();
        assert_eq!(report.copied_tracks, 4);
        assert_eq!(report.skipped, 1);
        assert_eq!(report.written.len(), 3);
        let path = Path::new(&report.written[0]);
        let package = path.parent().unwrap();
        let moved = temp.path().join("перенесённый сет");
        fs::rename(package, &moved).unwrap();
        let paths = [
            "Tracks/0001 музыка.mp3",
            "Tracks/0002 музыка.mp3",
            "Tracks/0003 музыка.mp3",
            "Tracks/0004 музыка.mp3",
        ];
        let expected_paths = [&paths[..], &paths[..3], &paths[3..]];
        for (playlist, expected) in report.written.iter().zip(expected_paths) {
            assert!(playlist.ends_with(".m3u"));
            let content =
                fs::read_to_string(moved.join(Path::new(playlist).file_name().unwrap())).unwrap();
            let entries: Vec<_> = content
                .lines()
                .filter(|line| !line.starts_with('#'))
                .collect();
            assert_eq!(entries, expected);
        }
        let expected_contents: [&[u8]; 4] = [b"test", b"test", b"other", b"test"];
        for (path, content) in paths.into_iter().zip(expected_contents) {
            assert_eq!(fs::read(moved.join(path)).unwrap(), content);
        }
        assert_eq!(fs::read(original).unwrap(), b"test");
        assert_eq!(fs::read(other).unwrap(), b"other");
        req.structure = ExportStructure::Sections;
        let sections_only = export(req, None).unwrap();
        assert_eq!(sections_only.copied_tracks, 4);
        assert_eq!(sections_only.written.len(), 2);
    }

    #[test]
    fn m3u_with_tracks_defaults_to_absolute_paths_to_the_exported_copies() {
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        req.format = ExportFormat::M3u;
        req.with_tracks = true;
        let original = &req.tracks["a"].path;
        let report = export(req.clone(), None).unwrap();
        assert_eq!(report.copied_tracks, 2);
        assert_eq!(report.written.len(), 2);
        let mut copies_in_full = Vec::new();
        for (index, file) in report.written.iter().enumerate() {
            let playlist = Path::new(file);
            let tracks = playlist.parent().unwrap().join("Tracks");
            let content = fs::read_to_string(playlist).unwrap();
            let paths: Vec<_> = content
                .lines()
                .filter(|line| !line.starts_with('#'))
                .collect();
            assert_eq!(paths.len(), 2);
            assert_ne!(paths[0], paths[1]);
            for path in &paths {
                let copy = Path::new(path);
                assert!(copy.is_absolute());
                assert_ne!(*path, original);
                assert!(crate::library::path::is_same_or_under(copy, &tracks));
                assert_eq!(fs::read(copy).unwrap(), b"test");
            }
            if index == 0 {
                copies_in_full.extend(paths.into_iter().map(str::to_owned));
            } else {
                assert_eq!(paths, copies_in_full);
            }
        }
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
        // «й» в NFD — 4 байта: 100 символов дали бы 400 байт, предел — 200.
        let long = clean_name(&"й".repeat(100));
        assert_eq!(long.chars().count(), 50);
        assert_eq!(clean_name(&"ж".repeat(150)).chars().count(), 100);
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

    /// Golden-тест содержимого плейлистов (§9.5, §12): метка, длительность, запасное название
    /// из имени файла, перевод строки ОС, порядок секций.
    #[test]
    fn golden_playlist_contents() {
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        let bare_path = temp.path().join("без тегов.flac");
        fs::write(&bare_path, b"bare").unwrap();
        let mut bare = req.tracks["a"].clone();
        bare.id = "b".into();
        bare.path = bare_path.to_string_lossy().into_owned();
        bare.title = None;
        bare.artist = Some("Строка\nс переводом".into());
        bare.duration = None;
        req.tracks.insert("b".into(), bare);
        req.sections.push(Section {
            id: SectionId::WarmUp,
            name: "Warm-up".into(),
            color: "red".into(),
            collapsed: false,
            entries: vec![Entry {
                entry_id: "4".into(),
                track_id: "b".into(),
            }],
        });
        let report = export(req.clone(), None).unwrap();
        assert_eq!(report.skipped, 1);
        let nl = if cfg!(windows) { "\r\n" } else { "\n" };
        let a = &req.tracks["a"].path;
        let b = &req.tracks["b"].path;
        let first = format!("#EXTINF:12,Артист - Название{nl}{a}{nl}");
        let second = format!("#EXTINF:-1,Строка с переводом - без тегов{nl}{b}{nl}");
        let read = |path: PathBuf| fs::read_to_string(path).unwrap();
        assert_eq!(
            read(temp.path().join("Сет.m3u8")),
            format!("#EXTM3U{nl}{first}{first}{second}")
        );
        assert_eq!(
            read(temp.path().join("Сет").join("1 Opening.m3u8")),
            format!("#EXTM3U{nl}{first}{first}")
        );
        assert_eq!(
            read(temp.path().join("Сет").join("2 Warm-up.m3u8")),
            format!("#EXTM3U{nl}{second}")
        );
        let bytes = fs::read(temp.path().join("Сет.m3u8")).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "без BOM");
    }

    /// EXP-02: длинные кириллические названия сета, секций и файлов треков с префиксами
    /// и расширениями укладываются в предел имени (255 байт UTF-8 в NFD на macOS).
    #[test]
    fn long_cyrillic_names_fit_file_name_limit() {
        use unicode_normalization::UnicodeNormalization;
        let temp = tempfile::tempdir().unwrap();
        let mut req = fixture(temp.path());
        req.set_name = "й".repeat(150);
        req.sections[1].name = "ё".repeat(150);
        let long_path = temp.path().join(format!("{}.mp3", "ж".repeat(120)));
        fs::write(&long_path, b"long").unwrap();
        let mut long = req.tracks["a"].clone();
        long.id = "long".into();
        long.path = long_path.to_string_lossy().into_owned();
        req.tracks.insert("long".into(), long);
        req.sections[1].entries.push(Entry {
            entry_id: "4".into(),
            track_id: "long".into(),
        });
        let base = fs::canonicalize(temp.path()).unwrap();
        let check = |path: &Path| {
            for component in path.strip_prefix(&base).unwrap().components() {
                let name = component.as_os_str().to_str().unwrap();
                let bytes = name.nfd().collect::<String>().len();
                assert!(bytes <= 255, "{bytes} байт: {name}");
            }
        };
        for (format, with_tracks) in [(ExportFormat::M3u8, false), (ExportFormat::M3u, true)] {
            let mut req = req.clone();
            req.format = format;
            req.with_tracks = with_tracks;
            let report = export(req, None).unwrap();
            assert_eq!(report.written.len(), 2);
            for playlist in &report.written {
                let path = Path::new(playlist);
                assert!(path.is_file());
                check(path);
                if with_tracks {
                    let tracks = path.parent().unwrap().join("Tracks");
                    for copy in fs::read_dir(tracks).unwrap() {
                        check(&copy.unwrap().path());
                    }
                }
            }
        }
    }

    #[test]
    fn reveal_selects_full_playlist_or_its_folder() {
        // Ожидаемое тоже нормализуется: на Windows `/export` получает букву диска (D-17).
        let expect = |p: &str| Some(crate::library::path::normalize_path(Path::new(p)));
        let dir = Path::new("/export");
        let full = vec![
            "/export/Сет.m3u".to_owned(),
            "/export/Сет/1 Opening.m3u".to_owned(),
        ];
        assert_eq!(reveal_target(dir, &full), expect("/export/Сет.m3u"));
        let sections = vec!["/export/Сет/1 Opening.m3u".to_owned()];
        assert_eq!(reveal_target(dir, &sections), expect("/export/Сет"));
        let bundle = vec!["/export/Сет - x1/Весь сет.m3u".to_owned()];
        assert_eq!(reveal_target(dir, &bundle), expect("/export/Сет - x1"));
        assert_eq!(reveal_target(dir, &[]), None);
    }
}
