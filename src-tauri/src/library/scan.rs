//! Быстрое сканирование по именам (LIB-02, LIB-04, LIB-06, NFR-01, NFR-06: только чтение).

use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use walkdir::WalkDir;

use super::natural::natural_cmp;
use super::path::path_to_id;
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

/// `FILE_ATTRIBUTE_HIDDEN`.
#[cfg(any(windows, test))]
pub const WIN_ATTR_HIDDEN: u32 = 0x2;
/// `FILE_ATTRIBUTE_SYSTEM`.
#[cfg(any(windows, test))]
pub const WIN_ATTR_SYSTEM: u32 = 0x4;

/// Windows (LIB-02): элемент со скрытым или системным атрибутом пропускается
/// (`$RECYCLE.BIN`, `System Volume Information`). Чистая функция, проверяется на любой ОС.
#[cfg(any(windows, test))]
pub fn is_hidden_or_system_attrs(attrs: u32) -> bool {
    attrs & (WIN_ATTR_HIDDEN | WIN_ATTR_SYSTEM) != 0
}

/// Нужно ли пропустить запись обхода (корень сюда не попадает).
fn is_skipped(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 {
        return false;
    }
    let name = entry.file_name();
    if is_hidden_name(name) {
        return true;
    }
    // Имена не в UTF-8 не получат идентификатор: не спускаемся в такие папки вовсе.
    if name.to_str().is_none() {
        eprintln!("[library] имя не UTF-8, пропущено: {:?}", entry.path());
        return true;
    }
    #[cfg(windows)]
    {
        use walkdir::os::windows::MetadataExt;
        if let Ok(m) = entry.metadata() {
            if is_hidden_or_system_attrs(m.file_attributes()) {
                return true;
            }
        }
    }
    false
}

/// Время изменения в unix ms (0, если неизвестно).
pub fn mtime_ms(modified: io::Result<SystemTime>) -> u64 {
    modified
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Трек библиотеки без тегов по размеру и времени изменения файла.
pub fn make_track(id: TrackId, size: u64, modified: io::Result<SystemTime>) -> Track {
    Track {
        id: id.clone(),
        path: id,
        size,
        mtime: mtime_ms(modified),
        source: TrackSource::Library,
        title: None,
        artist: None,
        duration: None,
        bpm: None,
        key: None,
        status: TrackStatus::Ok,
    }
}

/// Результат обхода.
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub tree: FolderNode,
    pub tracks: Vec<Track>,
    /// Папки, содержимое которых не удалось прочитать (ошибка доступа, ввода-вывода). Исчезнувшие
    /// во время обхода (`NotFound`) сюда не входят. Если путь ошибки неизвестен, здесь корень.
    pub unreadable: Vec<std::path::PathBuf>,
    /// Файлы, у которых не удалось прочитать метаданные (кроме исчезнувших). Только у
    /// [`scan_tree_raw`] они остаются в `tree` (без записи в `tracks`); [`scan_tree`] их убирает.
    pub unreadable_files: Vec<TrackId>,
}

/// Убирает из дерева узлы папок `drop_dirs` и файлы `drop_files`; папки, оставшиеся пустыми,
/// удаляются. Корень остаётся всегда.
pub fn prune_tree(
    mut node: FolderNode,
    drop_dirs: &[std::path::PathBuf],
    drop_files: &std::collections::HashSet<TrackId>,
) -> FolderNode {
    fn go(
        node: FolderNode,
        dirs: &[std::path::PathBuf],
        files: &std::collections::HashSet<TrackId>,
    ) -> Option<FolderNode> {
        if dirs.iter().any(|d| Path::new(&node.path) == d) {
            return None;
        }
        let mut node = node;
        node.files.retain(|id| !files.contains(id));
        node.folders = node
            .folders
            .into_iter()
            .filter_map(|f| go(f, dirs, files))
            .collect();
        if node.folders.is_empty() && node.files.is_empty() {
            None
        } else {
            Some(node)
        }
    }
    node.files.retain(|id| !drop_files.contains(id));
    node.folders = node
        .folders
        .into_iter()
        .filter_map(|f| go(f, drop_dirs, drop_files))
        .collect();
    node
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
        sort_folders(&mut self.folders);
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

/// Порядок подпапок: натурально по имени, затем по пути.
pub fn sort_folders(folders: &mut [FolderNode]) {
    folders.sort_by(|a, b| natural_cmp(&a.name, &b.name).then_with(|| a.path.cmp(&b.path)));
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
    let mut res = scan_tree_raw(root)?;
    if !res.unreadable_files.is_empty() {
        let drop: std::collections::HashSet<TrackId> =
            res.unreadable_files.iter().cloned().collect();
        res.tree = prune_tree(res.tree, &[], &drop);
    }
    Ok(res)
}

/// Как [`scan_tree`], но файлы с ошибкой метаданных остаются в дереве (см.
/// `ScanResult::unreadable_files`): вызывающий решает, сохранить прежнюю запись или убрать.
pub fn scan_tree_raw(root: &Path) -> Result<ScanResult, AppError> {
    check_root(root)?;

    let mut tracks: Vec<Track> = Vec::new();
    let mut skipped_non_utf8 = 0usize;
    let mut skipped_errors = 0usize;
    let mut unreadable: Vec<std::path::PathBuf> = Vec::new();
    let mut unreadable_files: Vec<TrackId> = Vec::new();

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
        .filter_entry(|e| !is_skipped(e));

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                skipped_errors += 1;
                eprintln!("[library] пропуск при обходе: {err}");
                let gone = err
                    .io_error()
                    .is_some_and(|e| e.kind() == io::ErrorKind::NotFound);
                if !gone {
                    unreadable.push(
                        err.path()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| root.to_path_buf()),
                    );
                }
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
            // Имя уже проверено фильтром, поэтому идентификатор есть всегда.
            let Some(id) = path_to_id(entry.path()) else {
                skipped_non_utf8 += 1;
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
                    // Исчезнувший файл просто пропускаем. Иначе непрочитанным считается сам
                    // файл (не папка): он остаётся в дереве, решение — за вызывающим.
                    if err
                        .io_error()
                        .is_none_or(|e| e.kind() != io::ErrorKind::NotFound)
                    {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if let Some(top) = stack.last_mut() {
                            top.files.push((name, id.clone()));
                        }
                        unreadable_files.push(id);
                    }
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(top) = stack.last_mut() {
                top.files.push((name, id.clone()));
            }
            tracks.push(make_track(id, meta.len(), meta.modified()));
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

    Ok(ScanResult {
        tree,
        tracks,
        unreadable,
        unreadable_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::path::normalize_path;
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

    #[test]
    fn hidden_system_attrs_predicate() {
        assert!(is_hidden_or_system_attrs(WIN_ATTR_HIDDEN));
        assert!(is_hidden_or_system_attrs(WIN_ATTR_SYSTEM));
        assert!(is_hidden_or_system_attrs(0x2 | 0x10)); // hidden + directory
        assert!(is_hidden_or_system_attrs(0x4 | 0x20));
        assert!(!is_hidden_or_system_attrs(0x10)); // directory
        assert!(!is_hidden_or_system_attrs(0x20)); // archive
        assert!(!is_hidden_or_system_attrs(0));
    }

    /// Windows: скрытые и системные файлы/папки пропускаются, корень — нет.
    #[cfg(windows)]
    #[test]
    fn windows_hidden_and_system_are_skipped() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("ok.mp3"), b"x").unwrap();
        fs::write(root.join("hid.mp3"), b"x").unwrap();
        fs::create_dir(root.join("$RECYCLE.BIN")).unwrap();
        fs::write(root.join("$RECYCLE.BIN/a.mp3"), b"x").unwrap();
        let attrib = |flag: &str, p: PathBuf| {
            let st = Command::new("attrib").arg(flag).arg(p).status().unwrap();
            assert!(st.success());
        };
        attrib("+H", root.join("hid.mp3"));
        attrib("+S", root.join("$RECYCLE.BIN"));
        let res = scan_tree(&root).unwrap();
        assert_eq!(res.tracks.len(), 1);
        assert!(res.tracks[0].id.ends_with("ok.mp3"));
        // Скрытый корень сам не пропускается.
        attrib("+H", root.clone());
        assert_eq!(scan_tree(&root).unwrap().tracks.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_dirs_are_not_entered() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let bad = root.join(std::ffi::OsStr::from_bytes(b"bad\xff"));
        // На некоторых ФС (например, APFS) не-UTF-8 имена запрещены: тогда проверять нечего.
        if fs::create_dir(&bad).is_err() {
            return;
        }
        fs::write(bad.join("a.mp3"), b"x").unwrap();
        fs::write(root.join("ok.mp3"), b"x").unwrap();
        let res = scan_tree(&root).unwrap();
        assert_eq!(res.tracks.len(), 1);
        assert_eq!(res.tree.folders.len(), 0);
    }

    /// NFR-01: 20 000 файлов в ~200 папках — дерево по именам быстро (порог с запасом для debug-сборки
    /// и медленных CI-дисков), плюс сериализация ответа `scan_library` в JSON.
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
        println!("NFR-01: 20 000 файлов просканированы за {elapsed:?}");
        assert_eq!(res.tracks.len(), 20_000);
        assert_eq!(res.tree.folders.len(), 200);
        assert!(
            elapsed.as_secs_f64() < 10.0,
            "слишком медленно: {elapsed:?}"
        );

        let scan = crate::library::LibraryScan {
            scan_id: 1,
            root: root.to_string_lossy().into_owned(),
            tree: res.tree,
            tracks: res.tracks,
        };
        let start = Instant::now();
        let json = serde_json::to_string(&scan).unwrap();
        let ser = start.elapsed();
        println!(
            "NFR-01: сериализация LibraryScan (20 000 треков) в JSON: {ser:?}, {} КБ",
            json.len() / 1024
        );
        assert!(
            ser.as_secs_f64() < 5.0,
            "сериализация слишком медленная: {ser:?}"
        );
    }
}
