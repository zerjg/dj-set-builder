//! Слежение за папкой (LIB-05): чистые функции диффа и запуск `notify`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebounceEventResult, Debouncer, RecommendedCache};

use super::scan::{empty_tree, is_supported_ext, scan_tree};
use crate::model::{FolderNode, Track, TrackId};

pub type Watcher = Debouncer<RecommendedWatcher, RecommendedCache>;

pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// Изменения между двумя состояниями.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub tree: FolderNode,
    pub added: Vec<Track>,
    pub removed: Vec<TrackId>,
}

/// Сравнивает множество id с новым списком треков. `None`, если ничего не изменилось.
pub fn diff(
    prev: &HashSet<TrackId>,
    tree: FolderNode,
    tracks: Vec<Track>,
) -> (Option<Change>, HashSet<TrackId>) {
    let now: HashSet<TrackId> = tracks.iter().map(|t| t.id.clone()).collect();
    let mut removed: Vec<TrackId> = prev.difference(&now).cloned().collect();
    removed.sort();
    let added: Vec<Track> = tracks
        .into_iter()
        .filter(|t| !prev.contains(&t.id))
        .collect();
    if added.is_empty() && removed.is_empty() {
        return (None, now);
    }
    (
        Some(Change {
            tree,
            added,
            removed,
        }),
        now,
    )
}

/// Пересканирует корень и сравнивает с `prev`. Если корень пропал или недоступен —
/// пустое дерево и все прежние треки в `removed`; второй элемент `true` — слежение пора
/// остановить.
pub fn rescan_diff(
    root: &Path,
    prev: &HashSet<TrackId>,
) -> (Option<Change>, HashSet<TrackId>, bool) {
    match scan_tree(root) {
        Ok(res) => {
            let (change, now) = diff(prev, res.tree, res.tracks);
            (change, now, false)
        }
        Err(err) => {
            eprintln!("[library] корень недоступен, слежение остановлено: {err}");
            let mut removed: Vec<TrackId> = prev.iter().cloned().collect();
            removed.sort();
            let change = Change {
                tree: empty_tree(root),
                added: Vec::new(),
                removed,
            };
            (Some(change), HashSet::new(), true)
        }
    }
}

/// Нужно ли реагировать на изменение пути: скрытые элементы внутри корня и неподдерживаемые
/// файлы игнорируются. Папки (и удалённые пути неизвестного типа) считаются значимыми.
pub fn is_relevant(root: &Path, path: &Path) -> bool {
    let rel = path.strip_prefix(root).unwrap_or(path);
    if rel
        .components()
        .any(|c| c.as_os_str().to_str().is_some_and(|s| s.starts_with('.')))
    {
        return false;
    }
    if is_supported_ext(path) {
        return true;
    }
    !path.is_file()
}

/// Запускает слежение. `on_change` вызывается из потока `notify`; возвращённый объект
/// нужно держать, пока слежение нужно (drop = остановка).
pub fn start_watch(
    root: &Path,
    initial: HashSet<TrackId>,
    cancel: Arc<AtomicBool>,
    mut on_change: impl FnMut(Change) + Send + 'static,
) -> Result<Watcher, notify::Error> {
    let root_buf = root.to_path_buf();
    let mut known = initial;
    let mut stopped = false;
    let mut debouncer = new_debouncer(DEBOUNCE, None, {
        let root = root_buf.clone();
        move |res: DebounceEventResult| {
            if stopped || cancel.load(Ordering::Relaxed) {
                return;
            }
            let events = match res {
                Ok(events) => events,
                Err(errs) => {
                    for e in errs {
                        eprintln!("[library] ошибка слежения: {e}");
                    }
                    return;
                }
            };
            let relevant = events
                .iter()
                .any(|ev| ev.paths.iter().any(|p| is_relevant(&root, p)));
            if !relevant {
                return;
            }
            let (change, now, stop) = rescan_diff(&root, &known);
            known = now;
            stopped = stop;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            if let Some(change) = change {
                on_change(change);
            }
        }
    })?;
    debouncer.watch(&root_buf, RecursiveMode::Recursive)?;
    Ok(debouncer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::path::normalize_path;
    use std::fs;

    fn ids(c: &Change) -> (Vec<String>, Vec<String>) {
        let name = |p: &str| {
            Path::new(p)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        (
            c.added.iter().map(|t| name(&t.id)).collect(),
            c.removed.iter().map(|t| name(t)).collect(),
        )
    }

    fn state(root: &Path) -> HashSet<TrackId> {
        scan_tree(root)
            .unwrap()
            .tracks
            .into_iter()
            .map(|t| t.id)
            .collect()
    }

    #[test]
    fn detects_add_remove_rename() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        fs::write(root.join("b.mp3"), b"x").unwrap();
        let prev = state(&root);

        // Ничего не изменилось (+ скрытый и неподдерживаемый файлы).
        fs::write(root.join(".c.mp3"), b"x").unwrap();
        fs::write(root.join("n.txt"), b"x").unwrap();
        let (c, _, stop) = rescan_diff(&root, &prev);
        assert!(c.is_none() && !stop);

        // Добавление.
        fs::create_dir(root.join("Папка")).unwrap();
        fs::write(root.join("Папка/new.FLAC"), b"x").unwrap();
        let (c, prev2, _) = rescan_diff(&root, &prev);
        let c = c.unwrap();
        assert_eq!(ids(&c), (vec!["new.FLAC".into()], vec![]));
        assert_eq!(c.tree.folders.len(), 1);

        // Удаление.
        fs::remove_file(root.join("a.mp3")).unwrap();
        let (c, prev3, _) = rescan_diff(&root, &prev2);
        assert_eq!(ids(&c.unwrap()), (vec![], vec!["a.mp3".into()]));

        // Переименование = removed + added.
        fs::rename(root.join("b.mp3"), root.join("b2.mp3")).unwrap();
        let (c, prev4, _) = rescan_diff(&root, &prev3);
        assert_eq!(
            ids(&c.unwrap()),
            (vec!["b2.mp3".into()], vec!["b.mp3".into()])
        );

        // Корень удалён: пустое дерево, всё removed, остановка.
        drop(dir);
        let (c, now, stop) = rescan_diff(&root, &prev4);
        let c = c.unwrap();
        assert!(stop && now.is_empty());
        assert!(c.tree.folders.is_empty() && c.tree.files.is_empty());
        assert_eq!(c.removed.len(), prev4.len());
        assert!(c.added.is_empty());
    }

    #[test]
    fn relevance() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        fs::write(root.join("a.txt"), b"x").unwrap();
        fs::create_dir(root.join("Vol.2")).unwrap();
        assert!(is_relevant(&root, &root.join("a.mp3")));
        assert!(is_relevant(&root, &root.join("gone.wav")));
        assert!(!is_relevant(&root, &root.join("a.txt")));
        assert!(!is_relevant(&root, &root.join(".DS_Store")));
        assert!(!is_relevant(&root, &root.join("._a.mp3")));
        assert!(!is_relevant(&root, &root.join(".hid/a.mp3")));
        assert!(is_relevant(&root, &root.join("Vol.2")));
    }

    /// Интеграция с реальным notify (с таймаутом).
    #[test]
    fn real_watcher_reports_changes() {
        use std::sync::mpsc;
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let _w = start_watch(&root, state(&root), cancel, move |c| {
            let _ = tx.send(c);
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        fs::write(root.join("new.mp3"), b"x").unwrap();
        let c = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("нет события");
        assert_eq!(ids(&c), (vec!["new.mp3".into()], vec![]));
    }
}
