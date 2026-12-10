//! Слежение за папкой (LIB-05): классификация событий `notify`, объединение изменений,
//! пересчёт дерева, недоступный корень.
//!
//! Один поток-«надзиратель» на сканирование. Он владеет наблюдателем и известным состоянием,
//! получает от `notify` уже классифицированные сигналы и решает, когда и что пересчитывать:
//! - полный пересчёт дерева — после [`Timing::quiet`] тишины, но не реже раза в
//!   [`Timing::max_wait`] при непрерывном потоке событий;
//! - `Modify` известного файла — без обхода дерева: сверяются `size`/`mtime` этого файла;
//! - потерянные события (`Rescan`, пустые `paths`, ошибки наблюдателя) — полный пересчёт;
//! - корень пропал или наблюдатель снят ОС — событие `rootAvailable: false`, опрос раз в
//!   [`Timing::poll`], после возврата — новый наблюдатель, пересчёт и `rootAvailable: true`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{ErrorKind as NotifyErrorKind, EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{
    new_debouncer_opt, Config as DebounceConfig, DebounceEventResult, Debouncer, NoCache,
};

use super::path::path_to_id;
use super::scan::{check_root, is_supported_ext, make_track, mtime_ms, scan_tree};
use crate::model::{AppError, AppErrorCode, FolderNode, Track, TrackId};

/// `NoCache` — без `FileIdMap`: тот обходит дерево с `follow_links(true)` (второй обход, возможные
/// циклы по ссылкам). Переименования нам не нужны: пересчёт сверяет множества путей.
pub type Watcher = Debouncer<RecommendedWatcher, NoCache>;

/// Временные параметры слежения.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Сглаживание событий внутри `notify`.
    pub debounce: Duration,
    /// Тишина, после которой пересчитываем.
    pub quiet: Duration,
    /// Максимальная задержка пересчёта при непрерывном потоке событий.
    pub max_wait: Duration,
    /// Период опроса недоступного корня.
    pub poll: Duration,
}

pub const TIMING: Timing = Timing {
    debounce: Duration::from_millis(250),
    quiet: Duration::from_millis(1000),
    max_wait: Duration::from_millis(5000),
    poll: Duration::from_millis(3000),
};

/// Как часто проверяем флаг отмены.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// Известные треки: id → (размер, mtime).
pub type Known = HashMap<TrackId, (u64, u64)>;

pub fn known_from(tracks: &[Track]) -> Known {
    tracks
        .iter()
        .map(|t| (t.id.clone(), (t.size, t.mtime)))
        .collect()
}

/// Результат пересчёта дерева.
#[derive(Debug, Clone)]
pub struct Diff {
    pub tree: FolderNode,
    pub added: Vec<Track>,
    pub removed: Vec<TrackId>,
    /// Треки, у которых изменились `size`/`mtime` (без тегов).
    pub modified: Vec<Track>,
}

impl Diff {
    pub fn structural(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

/// Сравнивает известное состояние с новым списком треков (чистая функция).
pub fn diff(known: &Known, tree: FolderNode, tracks: Vec<Track>) -> (Diff, Known) {
    let now = known_from(&tracks);
    let mut removed: Vec<TrackId> = known
        .keys()
        .filter(|id| !now.contains_key(*id))
        .cloned()
        .collect();
    removed.sort();
    let mut added = Vec::new();
    let mut modified = Vec::new();
    for t in tracks {
        match known.get(&t.id) {
            None => added.push(t),
            Some(&(size, mtime)) if (size, mtime) != (t.size, t.mtime) => modified.push(t),
            Some(_) => {}
        }
    }
    (
        Diff {
            tree,
            added,
            removed,
            modified,
        },
        now,
    )
}

/// Корень пропал (а не просто временный сбой чтения).
pub fn root_gone(err: &AppError) -> bool {
    matches!(
        err.code,
        AppErrorCode::NotFound | AppErrorCode::NotADirectory
    )
}

/// Полный пересчёт дерева против известного состояния.
pub fn rescan(root: &Path, known: &Known) -> Result<(Diff, Known), AppError> {
    let res = scan_tree(root)?;
    // Корень мог исчезнуть посреди обхода: ошибки вложенных элементов обход пропускает,
    // и тогда результат выглядел бы как «все треки удалены».
    check_root(root)?;
    Ok(diff(known, res.tree, res.tracks))
}

/// Сигнал от наблюдателя, уже классифицированный.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// Нужен полный пересчёт (создание/удаление/переименование, потерянные события, ошибки).
    Rescan,
    /// Изменилось содержимое/метаданные файла поддерживаемого формата.
    Modified(PathBuf),
    /// Наблюдатель снят ОС (путь пропал).
    Lost,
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

/// Классифицирует пачку событий `notify`.
pub fn classify(root: &Path, res: &DebounceEventResult) -> Vec<Signal> {
    let events = match res {
        Ok(events) => events,
        Err(errs) => {
            return errs
                .iter()
                .map(|e| {
                    eprintln!("[library] ошибка слежения: {e}");
                    match &e.kind {
                        NotifyErrorKind::PathNotFound | NotifyErrorKind::WatchNotFound => {
                            Signal::Lost
                        }
                        NotifyErrorKind::Io(io) if io.kind() == std::io::ErrorKind::NotFound => {
                            Signal::Lost
                        }
                        // Остальное: события могли потеряться, пересчитаем.
                        _ => Signal::Rescan,
                    }
                })
                .collect();
        }
    };
    let mut out = Vec::new();
    for ev in events {
        if ev.need_rescan() || ev.paths.is_empty() {
            out.push(Signal::Rescan);
            continue;
        }
        let point = matches!(
            ev.kind,
            EventKind::Modify(ModifyKind::Data(_))
                | EventKind::Modify(ModifyKind::Metadata(_))
                | EventKind::Modify(ModifyKind::Any)
                | EventKind::Modify(ModifyKind::Other)
        );
        for p in &ev.paths {
            if !is_relevant(root, p) {
                continue;
            }
            if point {
                // Изменение папки не меняет дерево; создание/удаление внутри придёт отдельно.
                if is_supported_ext(p) {
                    out.push(Signal::Modified(p.clone()));
                }
            } else if !matches!(ev.kind, EventKind::Access(_)) {
                // Создание, удаление, переименование и всё неопределённое — полный пересчёт.
                out.push(Signal::Rescan);
            }
        }
    }
    out
}

/// Накопленные изменения, ожидающие обработки.
#[derive(Debug, Clone)]
pub struct Pending {
    pub first: Instant,
    pub last: Instant,
    pub full: bool,
    pub modified: HashSet<PathBuf>,
}

/// Момент, когда накопленные события пора обработать: через `quiet` после последнего события,
/// но не позже `max_wait` после первого (чистая функция).
pub fn due_at(first: Instant, last: Instant, timing: &Timing) -> Instant {
    (last + timing.quiet).min(first + timing.max_wait)
}

impl Pending {
    fn new(now: Instant) -> Self {
        Self {
            first: now,
            last: now,
            full: false,
            modified: HashSet::new(),
        }
    }

    /// Пересчёт, который нужно выполнить немедленно.
    fn immediate(now: Instant, timing: &Timing) -> Self {
        let mut p = Self::new(now);
        p.full = true;
        if let Some(t) = now.checked_sub(timing.quiet) {
            p.last = t;
        }
        p
    }

    /// Повтор позже: после временной ошибки. `delay` — через сколько примерно.
    fn retry(now: Instant, delay: Duration, timing: &Timing) -> Self {
        let mut p = Self::new(now);
        p.full = true;
        p.last = now + delay.saturating_sub(timing.quiet);
        p
    }

    fn add(&mut self, now: Instant, signal: Signal) {
        self.last = now;
        match signal {
            Signal::Rescan => self.full = true,
            Signal::Modified(p) => {
                self.modified.insert(p);
            }
            Signal::Lost => {}
        }
    }

    pub fn due_at(&self, timing: &Timing) -> Instant {
        due_at(self.first, self.last, timing)
    }
}

/// Точечная проверка изменённых файлов. `None` — нужен полный пересчёт (файл неизвестен,
/// исчез или не файл). Обновляет `known`.
pub fn check_modified(known: &mut Known, paths: &HashSet<PathBuf>) -> Option<Vec<Track>> {
    let mut out = Vec::new();
    for p in paths {
        let id = path_to_id(p)?;
        let old = *known.get(&id)?;
        let meta = std::fs::metadata(p).ok()?;
        if !meta.is_file() {
            return None;
        }
        let new = (meta.len(), mtime_ms(meta.modified()));
        if new != old {
            known.insert(id.clone(), new);
            out.push(make_track(id, new.0, meta.modified()));
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Some(out)
}

/// Событие `library:changed` без `scanId`.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub root_available: bool,
    pub tree: FolderNode,
    pub added: Vec<Track>,
    pub removed: Vec<TrackId>,
}

/// Куда надзиратель отдаёт результаты.
pub trait Sink {
    /// Новое дерево или смена доступности корня.
    fn changed(&mut self, change: Change);
    /// Файлы с изменившимися `size`/`mtime` (без тегов): теги нужно перечитать.
    fn modified(&mut self, tracks: Vec<Track>);
}

fn start_watcher(
    root: &Path,
    debounce: Duration,
    tx: Sender<Signal>,
) -> Result<Watcher, notify::Error> {
    let root_buf = root.to_path_buf();
    let handler_root = root_buf.clone();
    let config = DebounceConfig::default().with_timeout(debounce);
    let mut debouncer = new_debouncer_opt::<_, RecommendedWatcher, NoCache>(
        config,
        move |res: DebounceEventResult| {
            for s in classify(&handler_root, &res) {
                let _ = tx.send(s);
            }
        },
        NoCache::new(),
    )?;
    debouncer.watch(&root_buf, RecursiveMode::Recursive)?;
    Ok(debouncer)
}

enum Mode {
    Watching,
    Unavailable { next_poll: Instant },
}

/// Состояние надзирателя.
struct Supervisor<'a, S: Sink> {
    root: PathBuf,
    cancel: &'a AtomicBool,
    timing: Timing,
    sink: &'a mut S,
    tree: FolderNode,
    known: Known,
    /// `rootAvailable: false` отправлено, а `true` ещё нет.
    announced_unavailable: bool,
    watcher: Option<Watcher>,
    pending: Option<Pending>,
    mode: Mode,
}

impl<S: Sink> Supervisor<'_, S> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn enter_unavailable(&mut self, announce: bool) {
        self.watcher = None;
        self.pending = None;
        if announce && !self.announced_unavailable && !self.cancelled() {
            self.announced_unavailable = true;
            self.sink.changed(Change {
                root_available: false,
                tree: self.tree.clone(),
                added: Vec::new(),
                removed: Vec::new(),
            });
        }
        self.mode = Mode::Unavailable {
            next_poll: Instant::now() + self.timing.poll,
        };
    }

    fn try_restore(&mut self, tx: &Sender<Signal>) {
        if check_root(&self.root).is_ok() {
            match start_watcher(&self.root, self.timing.debounce, tx.clone()) {
                Ok(w) => {
                    self.watcher = Some(w);
                    self.mode = Mode::Watching;
                    // Пересчёт после старта наблюдателя: ничего не теряем между ними.
                    self.pending = Some(Pending::immediate(Instant::now(), &self.timing));
                    return;
                }
                Err(e) => eprintln!("[library] слежение не запущено: {e}"),
            }
        }
        self.mode = Mode::Unavailable {
            next_poll: Instant::now() + self.timing.poll,
        };
    }

    fn process(&mut self, mut p: Pending) {
        if !p.full {
            match check_modified(&mut self.known, &p.modified) {
                Some(tracks) => {
                    if !tracks.is_empty() && !self.cancelled() {
                        self.sink.modified(tracks);
                    }
                }
                None => p.full = true,
            }
        }
        if !p.full {
            return;
        }
        match rescan(&self.root, &self.known) {
            Ok((d, known)) => {
                self.known = known;
                self.tree = d.tree.clone();
                if self.cancelled() {
                    return;
                }
                let restored = std::mem::take(&mut self.announced_unavailable);
                if restored || d.structural() {
                    self.sink.changed(Change {
                        root_available: true,
                        tree: d.tree,
                        added: d.added,
                        removed: d.removed,
                    });
                }
                if !d.modified.is_empty() {
                    self.sink.modified(d.modified);
                }
            }
            Err(e) if root_gone(&e) => {
                eprintln!("[library] корень недоступен: {e}");
                self.enter_unavailable(true);
            }
            Err(e) => {
                // Временный сбой (EIO, SMB…): известное состояние не трогаем, повторим позже.
                eprintln!("[library] пересчёт не удался, повтор позже: {e}");
                self.pending = Some(Pending::retry(
                    Instant::now(),
                    self.timing.poll,
                    &self.timing,
                ));
            }
        }
    }

    fn handle_signal(&mut self, signal: Signal) {
        if matches!(signal, Signal::Lost) {
            // Наблюдателя сняла ОС. Если корень на месте — тихо перезапустим по опросу,
            // иначе сообщим, что он недоступен.
            let gone = check_root(&self.root).is_err_and(|e| root_gone(&e));
            self.enter_unavailable(gone);
            return;
        }
        let now = Instant::now();
        self.pending
            .get_or_insert_with(|| Pending::new(now))
            .add(now, signal);
    }

    fn run(&mut self, tx: &Sender<Signal>, rx: &Receiver<Signal>) {
        loop {
            if self.cancelled() {
                return;
            }
            match self.mode {
                Mode::Unavailable { next_poll } => {
                    let now = Instant::now();
                    if now >= next_poll {
                        self.try_restore(tx);
                        continue;
                    }
                    // События в этом режиме не нужны.
                    let wait = (next_poll - now).min(CANCEL_POLL);
                    let _ = rx.recv_timeout(wait);
                    while rx.try_recv().is_ok() {}
                }
                Mode::Watching => {
                    let now = Instant::now();
                    let wait = self
                        .pending
                        .as_ref()
                        .map(|p| p.due_at(&self.timing).saturating_duration_since(now))
                        .unwrap_or(CANCEL_POLL)
                        .min(CANCEL_POLL);
                    match rx.recv_timeout(wait) {
                        Ok(s) => {
                            self.handle_signal(s);
                            while let Ok(s) = rx.try_recv() {
                                self.handle_signal(s);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    if matches!(self.mode, Mode::Watching) {
                        let due = self
                            .pending
                            .as_ref()
                            .is_some_and(|p| Instant::now() >= p.due_at(&self.timing));
                        if due {
                            if let Some(p) = self.pending.take() {
                                self.process(p);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Тело потока слежения: запускает наблюдателя, делает контрольный пересчёт против результата
/// скана (чтобы не потерять изменения во время обхода) и работает до отмены.
pub fn run(
    root: PathBuf,
    tree: FolderNode,
    known: Known,
    cancel: &AtomicBool,
    timing: Timing,
    sink: &mut impl Sink,
) {
    let (tx, rx) = mpsc::channel::<Signal>();
    let mut sup = Supervisor {
        root,
        cancel,
        timing,
        sink,
        tree,
        known,
        announced_unavailable: false,
        watcher: None,
        pending: None,
        mode: Mode::Unavailable {
            next_poll: Instant::now(),
        },
    };
    // Первая попытка запуска — сразу; при неудаче дальше работает опрос.
    sup.try_restore(&tx);
    sup.run(&tx, &rx);
}

/// Запускает [`run`] в отдельном потоке. Поток завершается после установки `cancel`.
pub fn spawn(
    root: PathBuf,
    tree: FolderNode,
    known: Known,
    cancel: Arc<AtomicBool>,
    timing: Timing,
    mut sink: impl Sink + Send + 'static,
) {
    let spawned = std::thread::Builder::new()
        .name("library-watch".into())
        .spawn(move || run(root, tree, known, &cancel, timing, &mut sink));
    if let Err(e) = spawned {
        eprintln!("[library] не удалось запустить поток слежения: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::path::normalize_path;
    use notify::event::{CreateKind, DataChange, Flag, RemoveKind, RenameMode};
    use notify::Event;
    use notify_debouncer_full::DebouncedEvent;
    use std::fs;

    fn name(p: &str) -> String {
        Path::new(p)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn state(root: &Path) -> Known {
        known_from(&scan_tree(root).unwrap().tracks)
    }

    fn rescan_ok(root: &Path, known: &Known) -> (Diff, Known) {
        rescan(root, known).unwrap()
    }

    fn names(d: &Diff) -> (Vec<String>, Vec<String>, Vec<String>) {
        (
            d.added.iter().map(|t| name(&t.id)).collect(),
            d.removed.iter().map(|t| name(t)).collect(),
            d.modified.iter().map(|t| name(&t.id)).collect(),
        )
    }

    #[test]
    fn detects_add_remove_rename_modify() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        fs::write(root.join("b.mp3"), b"x").unwrap();
        let prev = state(&root);

        // Скрытые и неподдерживаемые файлы не влияют.
        fs::write(root.join(".c.mp3"), b"x").unwrap();
        fs::write(root.join("n.txt"), b"x").unwrap();
        let (d, _) = rescan_ok(&root, &prev);
        assert!(!d.structural() && d.modified.is_empty());

        // Добавление.
        fs::create_dir(root.join("Папка")).unwrap();
        fs::write(root.join("Папка/new.FLAC"), b"x").unwrap();
        let (d, prev2) = rescan_ok(&root, &prev);
        assert_eq!(names(&d), (vec!["new.FLAC".into()], vec![], vec![]));
        assert_eq!(d.tree.folders.len(), 1);

        // Удаление.
        fs::remove_file(root.join("a.mp3")).unwrap();
        let (d, prev3) = rescan_ok(&root, &prev2);
        assert_eq!(names(&d), (vec![], vec!["a.mp3".into()], vec![]));

        // Переименование = removed + added.
        fs::rename(root.join("b.mp3"), root.join("b2.mp3")).unwrap();
        let (d, prev4) = rescan_ok(&root, &prev3);
        assert_eq!(
            names(&d),
            (vec!["b2.mp3".into()], vec!["b.mp3".into()], vec![])
        );

        // Изменение размера.
        fs::write(root.join("b2.mp3"), b"longer content").unwrap();
        let (d, prev5) = rescan_ok(&root, &prev4);
        assert_eq!(names(&d), (vec![], vec![], vec!["b2.mp3".into()]));
        assert_eq!(d.modified[0].size, 14);
        assert!(!d.structural());

        // Корень удалён: ошибка NotFound, известное состояние не трогаем.
        drop(dir);
        let e = rescan(&root, &prev5).unwrap_err();
        assert!(root_gone(&e));
    }

    #[test]
    fn check_modified_points_and_escalation() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let f = root.join("a.mp3");
        fs::write(&f, b"x").unwrap();
        let mut known = state(&root);
        let one = |p: &Path| HashSet::from([p.to_path_buf()]);

        // Не изменился.
        assert_eq!(check_modified(&mut known, &one(&f)), Some(vec![]));
        // Изменился.
        fs::write(&f, b"xyz").unwrap();
        let got = check_modified(&mut known, &one(&f)).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].size, 3);
        // Повторно — уже без изменений.
        assert_eq!(check_modified(&mut known, &one(&f)), Some(vec![]));
        // Неизвестный файл и удалённый — полный пересчёт.
        let other = root.join("new.mp3");
        fs::write(&other, b"x").unwrap();
        assert_eq!(check_modified(&mut known, &one(&other)), None);
        fs::remove_file(&f).unwrap();
        assert_eq!(check_modified(&mut known, &one(&f)), None);
    }

    #[test]
    fn coalescing_schedule() {
        let t = Timing {
            debounce: Duration::from_millis(250),
            quiet: Duration::from_secs(1),
            max_wait: Duration::from_secs(5),
            poll: Duration::from_secs(3),
        };
        let t0 = Instant::now();
        let s = |ms: u64| t0 + Duration::from_millis(ms);
        // Одно событие: через 1 с тишины.
        assert_eq!(due_at(s(0), s(0), &t), s(1000));
        // Серия событий сдвигает срок.
        assert_eq!(due_at(s(0), s(700), &t), s(1700));
        assert_eq!(due_at(s(0), s(3000), &t), s(4000));
        // Непрерывный поток: не позже 5 с от первого события.
        assert_eq!(due_at(s(0), s(4500), &t), s(5000));
        assert_eq!(due_at(s(0), s(60_000), &t), s(5000));

        // Pending.
        let mut p = Pending::new(s(0));
        p.add(s(100), Signal::Rescan);
        p.add(s(400), Signal::Modified(PathBuf::from("/x/a.mp3")));
        assert!(p.full && p.modified.len() == 1);
        assert_eq!(p.first, s(0));
        assert_eq!(p.due_at(&t), s(1400));
        // Немедленный пересчёт: срок уже наступил.
        let now = Instant::now() + Duration::from_secs(10);
        assert!(Pending::immediate(now, &t).due_at(&t) <= now);
        // Повтор — позже.
        let r = Pending::retry(now, t.poll, &t);
        assert_eq!(r.due_at(&t), now + t.poll);
    }

    fn ev(kind: EventKind, paths: &[&Path]) -> DebouncedEvent {
        let mut e = Event::new(kind);
        for p in paths {
            e = e.add_path(p.to_path_buf());
        }
        DebouncedEvent::new(e, Instant::now())
    }

    #[test]
    fn classification() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let a = root.join("a.mp3");
        fs::write(&a, b"x").unwrap();
        let cls = |events: Vec<DebouncedEvent>| classify(&root, &Ok(events));

        assert_eq!(
            cls(vec![ev(EventKind::Create(CreateKind::File), &[&a])]),
            [Signal::Rescan]
        );
        assert_eq!(
            cls(vec![ev(
                EventKind::Remove(RemoveKind::File),
                &[&root.join("gone.wav")]
            )]),
            [Signal::Rescan]
        );
        assert_eq!(
            cls(vec![ev(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &[&a, &root.join("b.mp3")]
            )]),
            [Signal::Rescan, Signal::Rescan]
        );
        // Изменение данных известного поддерживаемого файла — точечно.
        assert_eq!(
            cls(vec![ev(
                EventKind::Modify(ModifyKind::Data(DataChange::Any)),
                &[&a]
            )]),
            [Signal::Modified(a.clone())]
        );
        // Изменение неподдерживаемого файла, скрытого и доступа — игнорируется.
        assert!(cls(vec![ev(
            EventKind::Modify(ModifyKind::Data(DataChange::Any)),
            &[&root.join("n.txt")]
        )])
        .is_empty());
        assert!(cls(vec![ev(
            EventKind::Create(CreateKind::File),
            &[&root.join(".x.mp3")]
        )])
        .is_empty());
        // Потерянные события: флаг Rescan и пустые paths.
        let mut rescan_ev = Event::new(EventKind::Other);
        rescan_ev = rescan_ev.set_flag(Flag::Rescan);
        assert_eq!(
            cls(vec![DebouncedEvent::new(rescan_ev, Instant::now())]),
            [Signal::Rescan]
        );
        assert_eq!(cls(vec![ev(EventKind::Any, &[])]), [Signal::Rescan]);
        // Ошибки наблюдателя.
        let err = |e: notify::Error| classify(&root, &Err(vec![e]));
        assert_eq!(err(notify::Error::generic("x")), [Signal::Rescan]);
        assert_eq!(err(notify::Error::path_not_found()), [Signal::Lost]);
        assert_eq!(err(notify::Error::watch_not_found()), [Signal::Lost]);
    }

    /// Приёмник событий для тестов.
    struct ChanSink {
        changes: Sender<Change>,
        modified: Sender<Vec<Track>>,
    }
    impl Sink for ChanSink {
        fn changed(&mut self, c: Change) {
            let _ = self.changes.send(c);
        }
        fn modified(&mut self, t: Vec<Track>) {
            let _ = self.modified.send(t);
        }
    }

    const FAST: Timing = Timing {
        debounce: Duration::from_millis(50),
        quiet: Duration::from_millis(150),
        max_wait: Duration::from_millis(1000),
        poll: Duration::from_millis(150),
    };

    struct Harness {
        cancel: Arc<AtomicBool>,
        changes: mpsc::Receiver<Change>,
        modified: mpsc::Receiver<Vec<Track>>,
    }
    impl Drop for Harness {
        fn drop(&mut self) {
            self.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn start(root: &Path) -> Harness {
        let scan = scan_tree(root).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let (ctx, changes) = mpsc::channel();
        let (mtx, modified) = mpsc::channel();
        spawn(
            root.to_path_buf(),
            scan.tree,
            known_from(&scan.tracks),
            Arc::clone(&cancel),
            FAST,
            ChanSink {
                changes: ctx,
                modified: mtx,
            },
        );
        // Даём наблюдателю запуститься.
        std::thread::sleep(Duration::from_millis(500));
        Harness {
            cancel,
            changes,
            modified,
        }
    }

    const WAIT: Duration = Duration::from_secs(15);

    #[test]
    fn real_watcher_reports_add_and_modify() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let h = start(&root);

        fs::write(root.join("new.mp3"), b"x").unwrap();
        let c = h.changes.recv_timeout(WAIT).expect("нет события");
        assert!(c.root_available);
        assert_eq!(c.added.len(), 1);
        assert_eq!(name(&c.added[0].id), "new.mp3");

        fs::write(root.join("a.mp3"), b"much longer content").unwrap();
        let m = h.modified.recv_timeout(WAIT).expect("нет modified");
        assert_eq!(m.len(), 1);
        assert_eq!(name(&m[0].id), "a.mp3");
        assert_eq!(m[0].size, 19);
    }

    #[test]
    fn changes_during_startup_are_not_lost() {
        // Контрольный пересчёт после старта наблюдателя находит то, что появилось после скана.
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let scan = scan_tree(&root).unwrap();
        fs::write(root.join("late.mp3"), b"x").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let (ctx, changes) = mpsc::channel();
        let (mtx, _modified) = mpsc::channel();
        spawn(
            root.clone(),
            scan.tree,
            known_from(&scan.tracks),
            Arc::clone(&cancel),
            FAST,
            ChanSink {
                changes: ctx,
                modified: mtx,
            },
        );
        let c = changes.recv_timeout(WAIT).expect("нет события");
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(c.added.len(), 1);
        assert_eq!(name(&c.added[0].id), "late.mp3");
    }

    #[test]
    fn root_disappears_and_returns() {
        let parent = tempfile::tempdir().unwrap();
        let root = normalize_path(&parent.path().join("lib"));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let h = start(&root);

        fs::remove_dir_all(&root).unwrap();
        let c = h.changes.recv_timeout(WAIT).expect("нет события о пропаже");
        assert!(!c.root_available);
        assert!(c.added.is_empty() && c.removed.is_empty());
        // Последнее известное дерево сохранено.
        assert_eq!(c.tree.files.len(), 1);

        // Корень вернулся (с другим составом): приходит root_available = true и дифф.
        fs::create_dir(&root).unwrap();
        fs::write(root.join("b.mp3"), b"x").unwrap();
        let c = h
            .changes
            .recv_timeout(WAIT)
            .expect("нет события о возврате");
        assert!(c.root_available);
        assert_eq!(c.added.len(), 1);
        assert_eq!(name(&c.added[0].id), "b.mp3");
        assert_eq!(c.removed.len(), 1);
        assert_eq!(name(&c.removed[0]), "a.mp3");

        // Слежение работает и дальше.
        fs::write(root.join("c.mp3"), b"x").unwrap();
        let c = h
            .changes
            .recv_timeout(WAIT)
            .expect("нет события после возврата");
        assert!(c.root_available);
        assert_eq!(name(&c.added[0].id), "c.mp3");
    }

    #[test]
    fn root_returns_unchanged_still_notifies() {
        let parent = tempfile::tempdir().unwrap();
        let root = normalize_path(&parent.path().join("lib"));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let h = start(&root);
        fs::remove_dir_all(&root).unwrap();
        assert!(!h.changes.recv_timeout(WAIT).unwrap().root_available);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let c = h
            .changes
            .recv_timeout(WAIT)
            .expect("нет события о возврате");
        assert!(c.root_available);
        assert!(c.added.is_empty() && c.removed.is_empty());
        assert_eq!(c.tree.files.len(), 1);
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
        assert!(is_relevant(&root, &root));
    }
}
