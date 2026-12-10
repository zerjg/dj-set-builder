//! Быстрое сканирование по именам (LIB-02, LIB-04, LIB-06, NFR-01, NFR-06: только чтение).

use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use walkdir::WalkDir;

use super::natural::natural_cmp;
use super::path::{normalize_path, path_to_id};
use crate::model::{AppError, AppErrorCode, FolderNode, Track, TrackId, TrackSource, TrackStatus};

/// Поддерживаемые расширения (SPEC §4), в нижнем регистре.
pub const SUPPORTED_EXTENSIONS: &[&str] =
    &["mp3", "wav", "aif", "aiff", "flac", "m4a", "aac", "ogg"];

pub fn is_supported_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            SUPPORTED_EXTENSIONS.contains(&e.as_str())
        })
        .unwrap_or(false)
}

fn is_hidden_name(name: &std::ffi::OsStr) -> bool {
    name.to_str().map(|n| n.starts_with('.')).unwrap_or(false)
}

/// Результат обхода.
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub tree: FolderNode,
    pub tracks: Vec<Track>,
}

pub fn io_error(err: &io::Error, root: &Path) -> AppError {
    let shown = root.display();
    match err.kind() {
        io::ErrorKind::NotFound => {
            AppError::new(AppErrorCode::NotFound, format!("Папка не найдена: {shown}"))
        }
        io::ErrorKind::PermissionDenied => AppError::new(
            AppErrorCode::PermissionDenied,
            format!("Нет доступа к папке: {shown}"),
        ),
        _ => AppError::new(
            AppErrorCode::Io,
            format!("Не удалось прочитать папку {shown}: {err}"),
        ),
    }
}

/// Проверяет, что `root` — доступная для чтения папка.
pub fn check_root(root: &Path) -> Result<(), AppError> {
    let meta = std::fs::metadata(root).map_err(|e| io_error(&e, root))?;
    if !meta.is_dir() {
        return Err(AppError::new(
            AppErrorCode::NotADirectory,
            format!("Это не папка: {}", root.display()),
        ));
    }
    std::fs::read_dir(root).map_err(|e| io_error(&e, root))?;
    Ok(())
}

struct Builder {
    name: String,
    path: String,
    folders: Vec<FolderNode>,
    /// (имя файла, id)
    files: Vec<(String, TrackId)>,
}

impl Builder {
    fn new(name: String, path: String) -> Self {
        Self {
            name,
            path,
            folders: Vec::new(),
            files: Vec::new(),
        }
    }

    /// Сортирует и превращает в узел. `None` — в поддереве нет музыки.
    fn finish(mut self) -> Option<FolderNode> {
        if self.folders.is_empty() && self.files.is_empty() {
            return None;
        }
        self.folders
            .sort_by(|a, b| natural_cmp(&a.name, &b.name).then_with(|| a.path.cmp(&b.path)));
        self.files
            .sort_by(|a, b| natural_cmp(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));
        Some(FolderNode {
            name: self.name,
            path: self.path,
            folders: self.folders,
            files: self.files.into_iter().map(|(_, id)| id).collect(),
        })
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Пустое дерево (корень без детей).
pub fn empty_tree(root: &Path) -> FolderNode {
    FolderNode {
        name: folder_name(root),
        path: root.to_string_lossy().into_owned(),
        folders: Vec::new(),
        files: Vec::new(),
    }
}

/// Обходит `root` (уже нормализованный) и строит дерево и треки без тегов.
/// Ошибки отдельных вложенных элементов не прерывают обход.
pub fn scan_tree(root: &Path) -> Result<ScanResult, AppError> {
    check_root(root)?;

    let mut tracks: Vec<Track> = Vec::new();
    let mut skipped_non_utf8 = 0usize;
    let mut skipped_errors = 0usize;

    let root_id = path_to_id(root).ok_or_else(|| {
        AppError::new(
            AppErrorCode::Io,
            "Путь к папке содержит символы, которые не удаётся обработать",
        )
    })?;
    let mut stack: Vec<Builder> = vec![Builder::new(folder_name(root), root_id)];

    let walker = WalkDir::new(root)
        .follow_links(false)
        .min_depth(1)
        .into_iter()
        .filter_entry(|e| !is_hidden_name(e.file_name()));

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                skipped_errors += 1;
                eprintln!("[library] пропуск при обходе: {err}");
                continue;
            }
        };
        let depth = entry.depth();
        // Закрываем папки, из которых вышли.
        while stack.len() > depth {
            if let Some(done) = stack.pop() {
                if let Some(node) = done.finish() {
                    if let Some(parent) = stack.last_mut() {
                        parent.folders.push(node);
                    }
                }
            }
        }

        let ft = entry.file_type();
        if ft.is_dir() {
            let Some(id) = path_to_id(entry.path()) else {
                skipped_non_utf8 += 1;
                eprintln!(
                    "[library] путь не UTF-8, папка пропущена: {:?}",
                    entry.path()
                );
                // Содержимое не обходим: walkdir всё равно спустится, поэтому кладём заглушку,
                // которая будет отброшена как пустая, а файлы внутри не получат валидного родителя.
                stack.push(Builder::new(String::new(), String::new()));
                continue;
            };
            stack.push(Builder::new(folder_name(entry.path()), id));
        } else if ft.is_file() && is_supported_ext(entry.path()) {
            let Some(id) = path_to_id(entry.path()) else {
                skipped_non_utf8 += 1;
                eprintln!("[library] путь не UTF-8, файл пропущен: {:?}", entry.path());
                continue;
            };
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(err) => {
                    skipped_errors += 1;
                    eprintln!("[library] нет метаданных {id}: {err}");
                    continue;
                }
            };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(top) = stack.last_mut() {
                top.files.push((name, id.clone()));
            }
            tracks.push(Track {
                id: id.clone(),
                path: id,
                size: meta.len(),
                mtime,
                source: TrackSource::Library,
                title: None,
                artist: None,
                duration: None,
                bpm: None,
                key: None,
                status: TrackStatus::Ok,
            });
        }
    }

    // Закрываем всё до корня.
    while stack.len() > 1 {
        if let Some(done) = stack.pop() {
            if let Some(node) = done.finish() {
                if let Some(parent) = stack.last_mut() {
                    parent.folders.push(node);
                }
            }
        }
    }
    let root_builder = stack.pop();
    let tree = match root_builder {
        Some(b) => {
            let (name, path) = (b.name.clone(), b.path.clone());
            b.finish().unwrap_or(FolderNode {
                name,
                path,
                folders: Vec::new(),
                files: Vec::new(),
            })
        }
        None => empty_tree(root),
    };

    if skipped_non_utf8 > 0 || skipped_errors > 0 {
        eprintln!(
            "[library] сканирование {}: пропущено не-UTF-8: {skipped_non_utf8}, ошибок доступа: {skipped_errors}",
            root.display()
        );
    }

    Ok(ScanResult { tree, tracks })
}

/// Нормализует и сканирует строковый путь корня.
pub fn scan_root_str(root: &str) -> Result<(String, ScanResult), AppError> {
    let norm = normalize_path(Path::new(root));
    let result = scan_tree(&norm)?;
    let root_id = norm.to_string_lossy().into_owned();
    Ok((root_id, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::Instant;

    fn fixtures() -> PathBuf {
        normalize_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/library"))
    }

    fn names(tree: &FolderNode) -> (Vec<&str>, Vec<String>) {
        (
            tree.folders.iter().map(|f| f.name.as_str()).collect(),
            tree.files
                .iter()
                .map(|f| {
                    Path::new(f)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect(),
        )
    }

    #[test]
    fn scans_fixtures() {
        let root = fixtures();
        let res = scan_tree(&root).unwrap();
        let tree = &res.tree;
        assert_eq!(tree.name, "library");
        let (folders, files) = names(tree);
        // «Peak Time» < «Разогрев» (латиница раньше кириллицы); Empty и Docs выброшены.
        assert_eq!(folders, ["Peak Time", "Разогрев"]);
        assert_eq!(files, ["Tagged.mp3", "Track 2.mp3", "Track 10.mp3"]);

        let (sub, peak) = names(&tree.folders[0]);
        assert!(sub.is_empty());
        assert_eq!(
            peak,
            ["Lossless.m4a", "Raw.aac", "Track 2.aiff", "Track 10.ogg"]
        );

        let (sub, files) = names(&tree.folders[1]);
        assert_eq!(sub, ["Вложенная папка"]);
        assert_eq!(files, ["01 Intro.wav", "02 Медленный.flac"]);
        assert_eq!(names(&tree.folders[1].folders[0]).1, ["Deep.m4a"]);

        assert_eq!(res.tracks.len(), 3 + 4 + 2 + 1);
        for t in &res.tracks {
            assert_eq!(t.source, TrackSource::Library);
            assert_eq!(t.status, TrackStatus::Ok);
            assert!(t.title.is_none() && t.artist.is_none() && t.duration.is_none());
            assert!(t.bpm.is_none() && t.key.is_none());
            assert!(t.size > 0 && t.mtime > 0);
            assert_eq!(t.id, t.path);
            assert!(t.id.starts_with(&tree.path));
            assert!(!t.id.contains("hidden") && !t.id.contains("._"));
        }
    }

    #[test]
    fn extension_case_and_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("TRACK.MP3"), b"x").unwrap();
        fs::write(root.join("b.Flac"), b"x").unwrap();
        fs::write(root.join("c.txt"), b"x").unwrap();
        fs::write(root.join("noext"), b"x").unwrap();
        fs::create_dir(root.join("onlytxt")).unwrap();
        fs::write(root.join("onlytxt/a.txt"), b"x").unwrap();
        fs::create_dir(root.join(".hiddendir")).unwrap();
        fs::write(root.join(".hiddendir/a.mp3"), b"x").unwrap();
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        fs::write(root.join("a/b/c/deep.ogg"), b"x").unwrap();
        fs::create_dir_all(root.join("empty/nested")).unwrap();

        let res = scan_tree(&root).unwrap();
        let (folders, files) = names(&res.tree);
        assert_eq!(folders, ["a"]);
        assert_eq!(files, ["b.Flac", "TRACK.MP3"]);
        assert_eq!(res.tracks.len(), 3);
        // Цепочка a/b/c сохранена.
        assert_eq!(res.tree.folders[0].folders[0].folders[0].files.len(), 1);
    }

    #[test]
    fn errors() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let e = scan_tree(&root.join("nope")).unwrap_err();
        assert_eq!(e.code, AppErrorCode::NotFound);
        fs::write(root.join("f.mp3"), b"x").unwrap();
        let e = scan_tree(&root.join("f.mp3")).unwrap_err();
        assert_eq!(e.code, AppErrorCode::NotADirectory);
    }

    #[cfg(unix)]
    #[test]
    fn permission_errors() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::create_dir(root.join("locked")).unwrap();
        fs::write(root.join("locked/a.mp3"), b"x").unwrap();
        fs::write(root.join("ok.mp3"), b"x").unwrap();
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        // Недоступная подпапка не валит сканирование.
        let res = scan_tree(&root);
        // Недоступный корень.
        let e = scan_tree(&root.join("locked"));
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        let res = res.unwrap();
        assert_eq!(res.tracks.len(), 1);
        // Под root-пользователем права не действуют.
        if let Err(e) = e {
            assert_eq!(e.code, AppErrorCode::PermissionDenied);
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("x.mp3"), b"x").unwrap();
        std::os::unix::fs::symlink(other.path(), root.join("link")).unwrap();
        std::os::unix::fs::symlink(other.path().join("x.mp3"), root.join("l.mp3")).unwrap();
        let res = scan_tree(&root).unwrap();
        assert!(res.tracks.is_empty());
    }

    /// NFR-01: 20 000 файлов в ~200 папках — дерево по именам быстрее 3 с.
    #[test]
    fn nfr01_twenty_thousand_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let exts = ["mp3", "wav", "flac", "m4a"];
        for d in 0..200 {
            let sub = root.join(format!("Папка {d}")).join("Вложенная");
            fs::create_dir_all(&sub).unwrap();
            for f in 0..100 {
                fs::write(sub.join(format!("Track {f}.{}", exts[f % exts.len()])), b"").unwrap();
            }
        }
        let start = Instant::now();
        let res = scan_tree(&root).unwrap();
        let elapsed = start.elapsed();
        eprintln!("NFR-01: 20 000 файлов просканированы за {elapsed:?}");
        assert_eq!(res.tracks.len(), 20_000);
        assert_eq!(res.tree.folders.len(), 200);
        assert!(elapsed.as_secs_f64() < 3.0, "слишком медленно: {elapsed:?}");
    }
}
