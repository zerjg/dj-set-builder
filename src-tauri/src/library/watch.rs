//! Слежение за папкой (LIB-05): классификация событий `notify`, объединение изменений,
//! пересчёт дерева, недоступный корень.
//!
//! Один поток-«надзиратель» на сканирование. Он владеет наблюдателем и известным состоянием,
//! получает от `notify` уже классифицированные сигналы и решает, когда и что пересчитывать:
//! - полный пересчёт дерева — после [`Timing::quiet`] тишины, но не реже раза в
//!   [`Timing::max_wait`] при непрерывном потоке событий;
//! - `Modify` известного файла — без обхода дерева: сверяются `size`/`mtime` этого файла;
//! - потерянные события (`Rescan`, пустые `paths`, ошибки наблюдателя) — полный пересчёт;
//! - корень пропал (или `PermissionDenied`, или три подряд ошибки `Io` при проверке/пересчёте) —
//!   событие `rootAvailable: false`, опрос раз в [`Timing::poll`], после возврата — новый
//!   наблюдатель, пересчёт и `rootAvailable: true`;
//! - любая ошибка наблюдателя (на Windows `notify` после фатальной ошибки сам снимает слежение) —
//!   перезапуск: старый наблюдатель снимается, корень проверяется, новый наблюдатель стартует с
//!   задержкой по экспоненте ([`Timing::restart_min`]…[`Timing::restart_max`]) и сразу делает
//!   полный пересчёт.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{
    new_debouncer_opt, Config as DebounceConfig, DebounceEventResult, Debouncer, NoCache,
};

use super::path::path_to_id;
use super::scan::{
    check_root, is_supported_ext, make_track, mtime_ms, prune_tree, scan_tree_raw, sort_folders,
    ScanResult,
};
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
    /// Минимальная задержка перезапуска наблюдателя после ошибки.
    pub restart_min: Duration,
    /// Предел экспоненциального роста задержки перезапуска.
    pub restart_max: Duration,
}

pub const TIMING: Timing = Timing {
    debounce: Duration::from_millis(250),
    quiet: Duration::from_millis(1000),
    max_wait: Duration::from_millis(5000),
    poll: Duration::from_millis(3000),
    restart_min: Duration::from_secs(2),
    restart_max: Duration::from_secs(30),
};

/// Сколько подряд ошибок `Io` при проверке корня или пересчёте считаются недоступностью.
pub const IO_FAILURES_LIMIT: u32 = 3;

/// Решение о состоянии корня по результату проверки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootVerdict {
    Available,
    /// Корень недоступен: объявляем `rootAvailable: false`, дальше опрос.
    Unavailable,
    /// Временный сбой: ничего не объявляем, повторим позже.
    Transient,
}

/// Счётчик ошибок проверки корня (чистая логика, без обращений к ФС).
#[derive(Debug, Default)]
pub struct RootHealth {
    io_failures: u32,
}

impl RootHealth {
    /// `None` — проверка прошла; `Some(err)` — ошибка. Пропажа корня и `PermissionDenied` —
    /// недоступность сразу; прочие ошибки (`Io`…) — после [`IO_FAILURES_LIMIT`] подряд.
    pub fn observe(&mut self, err: Option<&AppError>) -> RootVerdict {
        let Some(err) = err else {
            self.io_failures = 0;
            return RootVerdict::Available;
        };
        if root_gone(err) || err.code == AppErrorCode::PermissionDenied {
            self.io_failures = 0;
            return RootVerdict::Unavailable;
        }
        self.io_failures = self.io_failures.saturating_add(1);
        if self.io_failures >= IO_FAILURES_LIMIT {
            RootVerdict::Unavailable
        } else {
            RootVerdict::Transient
        }
    }
}

/// Задержка перед `streak`-м подряд перезапуском: `min`, `2·min`, `4·min`… не больше `max`.
pub fn restart_delay(streak: u32, min: Duration, max: Duration) -> Duration {
    let shift = streak.saturating_sub(1).min(16);
    min.saturating_mul(1u32 << shift).min(max)
}

/// Ограничение частоты перезапусков наблюдателя.
#[derive(Debug, Default)]
pub struct RestartBackoff {
    streak: u32,
    /// Момент регистрации последней ошибки и назначенная после неё задержка.
    last: Option<(Instant, Duration)>,
}

impl RestartBackoff {
    /// Регистрирует перезапуск в момент `now`, возвращает задержку до него. Серия сбрасывается,
    /// только если после запланированного перезапуска (`last + last_delay`) прошло не меньше
    /// `restart_max` без ошибок; при постоянной ошибке задержка держится на потолке.
    pub fn next(&mut self, now: Instant, timing: &Timing) -> Duration {
        let in_series = self.last.is_some_and(|(at, delay)| {
            now.saturating_duration_since(at + delay) < timing.restart_max
        });
        self.streak = if in_series {
            self.streak.saturating_add(1)
        } else {
            1
        };
        let delay = restart_delay(self.streak, timing.restart_min, timing.restart_max);
        self.last = Some((now, delay));
        delay
    }
}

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

/// Путь `id` лежит внутри одной из непрочитанных папок (или совпадает с ней).
fn under_any(unreadable: &[PathBuf], id: &str) -> bool {
    let p = Path::new(id);
    unreadable.iter().any(|u| p.starts_with(u))
}

/// Подставляет в новое дерево поддеревья непрочитанных папок из прежнего дерева. Возвращает
/// `None`, если сохранять нечего и нового узла нет.
fn merge_unreadable(
    prev: &FolderNode,
    new: Option<FolderNode>,
    unreadable: &[PathBuf],
) -> Option<FolderNode> {
    if unreadable.iter().any(|u| Path::new(&prev.path) == u) {
        return Some(prev.clone());
    }
    // Есть ли в прежнем поддереве что-то, что нужно сохранить.
    let mut node = new;
    let mut touched = false;
    for pc in &prev.folders {
        let slot = node
            .as_mut()
            .and_then(|n| n.folders.iter().position(|f| f.path == pc.path))
            .and_then(|i| node.as_mut().map(|n| n.folders.remove(i)));
        let had_new = slot.is_some();
        if let Some(merged) = merge_unreadable(pc, slot, unreadable) {
            let n = node.get_or_insert_with(|| FolderNode {
                name: prev.name.clone(),
                path: prev.path.clone(),
                folders: Vec::new(),
                files: Vec::new(),
            });
            n.folders.push(merged);
            touched = true;
        } else if had_new {
            touched = true;
        }
    }
    if touched {
        if let Some(n) = node.as_mut() {
            sort_folders(&mut n.folders);
        }
    }
    node
}

/// Полный пересчёт дерева против известного состояния.
///
/// Ошибки чтения: выбран вариант «сохранить прежнее», а не «повторить позже». Постоянная
/// проблема (нет прав на одну папку или файл) иначе блокировала бы все обновления библиотеки
/// навсегда. Нечитаемой считается только папка, которую не удалось прочитать
/// (`ScanResult::unreadable`): её треки остаются в `known` и в дереве (поддерево берётся из
/// `prev_tree`), `removed` по ним не формируется. Ошибка метаданных файла
/// (`ScanResult::unreadable_files`) касается только файла: известный сохраняет прежнюю запись,
/// неизвестный пропускается.
pub fn rescan(
    root: &Path,
    known: &Known,
    prev_tree: &FolderNode,
) -> Result<(Diff, Known), AppError> {
    let res = scan_tree_raw(root)?;
    // Корень мог исчезнуть посреди обхода: ошибки вложенных элементов обход пропускает,
    // и тогда результат выглядел бы как «все треки удалены».
    check_root(root)?;
    Ok(apply_scan(res, known, prev_tree))
}

/// Чистая часть [`rescan`]: сводит результат обхода с известным состоянием. Инвариант: каждый
/// id в `Diff::tree` есть в `known` либо в `Diff::added`.
pub fn apply_scan(res: ScanResult, known: &Known, prev_tree: &FolderNode) -> (Diff, Known) {
    let ScanResult {
        tree,
        mut tracks,
        unreadable,
        unreadable_files,
    } = res;
    if unreadable.is_empty() && unreadable_files.is_empty() {
        return diff(known, tree, tracks);
    }
    tracks.retain(|t| !under_any(&unreadable, &t.id));
    let bad_files: HashSet<TrackId> = unreadable_files.into_iter().collect();
    let keep_files: HashSet<&TrackId> = bad_files
        .iter()
        .filter(|id| known.contains_key(*id))
        .collect();
    let drop_files: HashSet<TrackId> = bad_files
        .iter()
        .filter(|id| !known.contains_key(*id))
        .cloned()
        .collect();
    // Узлы нечитаемых папок (в том числе частично прочитанные) и неизвестные нечитаемые файлы
    // убираем; прежние поддеревья известных папок возвращает слияние.
    let mut tree = prune_tree(tree, &unreadable, &drop_files);
    if !unreadable.is_empty() {
        tree = merge_unreadable(prev_tree, Some(tree), &unreadable)
            .unwrap_or_else(|| prev_tree.clone());
    }
    let (mut d, mut now) = diff(known, tree.clone(), tracks);
    d.tree = tree;
    for (id, v) in known {
        if under_any(&unreadable, id) || keep_files.contains(id) {
            now.insert(id.clone(), *v);
        }
    }
    d.removed
        .retain(|id| !under_any(&unreadable, id) && !keep_files.contains(id));
    (d, now)
}

/// Сигнал от наблюдателя, уже классифицированный.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// Нужен полный пересчёт (создание/удаление/переименование, потерянные события, ошибки).
    Rescan,
    /// Изменилось содержимое/метаданные файла поддерживаемого формата.
    Modified(PathBuf),
    /// Ошибка наблюдателя: он мог быть снят самим `notify` (Windows), события могли потеряться.
    Restart,
}

/// Служебные папки Windows, которые скрывает LIB-02 (сравнение без учёта регистра). Нужны на
/// случай, если путь уже удалён и атрибуты прочитать нельзя.
pub fn is_windows_system_name(name: &str) -> bool {
    ["$recycle.bin", "system volume information"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

/// Windows: элемент со скрытым/системным атрибутом (если существует). `symlink_metadata`: не
/// переходим по ссылкам и не ходим на цель.
#[cfg(windows)]
fn has_hidden_attrs(path: &Path) -> bool {
    use super::scan::is_hidden_or_system_attrs;
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(path).is_ok_and(|m| is_hidden_or_system_attrs(m.file_attributes()))
}

#[cfg(not(windows))]
fn has_hidden_attrs(_path: &Path) -> bool {
    false
}

/// Кэш проверки атрибутов папок в пределах пачки событий: путь → скрыта ли.
pub type HiddenCache = HashMap<PathBuf, bool>;

/// Нужно ли реагировать на изменение пути: скрытые по правилам LIB-02 элементы внутри корня
/// (имя на `.`; на Windows — атрибуты HIDDEN/SYSTEM у любого компонента под корнем, а также
/// `$RECYCLE.BIN` и `System Volume Information`) и неподдерживаемые файлы игнорируются. Папки
/// (и удалённые пути неизвестного типа) считаются значимыми.
#[cfg(test)]
pub fn is_relevant(root: &Path, path: &Path) -> bool {
    is_relevant_with(
        root,
        path,
        cfg!(windows),
        &mut HiddenCache::new(),
        &has_hidden_attrs,
    )
}

/// [`is_relevant`] с кэшем папок и внедряемой проверкой атрибутов `hidden` (вызывается только
/// при `check_attrs`). Атрибуты читаются у компонентов-папок; у самого файла поддерживаемого
/// формата — нет (хватает проверки имени и папок выше).
pub fn is_relevant_with(
    root: &Path,
    path: &Path,
    check_attrs: bool,
    cache: &mut HiddenCache,
    hidden: &dyn Fn(&Path) -> bool,
) -> bool {
    let under_root = path.strip_prefix(root).ok();
    let rel = under_root.unwrap_or(path);
    let supported = is_supported_ext(path);
    let comps: Vec<_> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n),
            _ => None,
        })
        .collect();
    let mut current = root.to_path_buf();
    for (i, n) in comps.iter().enumerate() {
        if let Some(s) = n.to_str() {
            if s.starts_with('.') || (cfg!(windows) && is_windows_system_name(s)) {
                return false;
            }
        }
        let is_last = i + 1 == comps.len();
        if check_attrs && under_root.is_some() && !(is_last && supported) {
            current.push(n);
            let h = *cache
                .entry(current.clone())
                .or_insert_with(|| hidden(&current));
            if h {
                return false;
            }
        }
    }
    if supported {
        return true;
    }
    !path.is_file()
}

/// Приводит путь события к виду корня: ФС может отдавать путь через `canonicalize(root)`
/// (симлинк в корне, `/private/var` на macOS), а идентификаторы строятся от `root`.
pub fn normalize_event_path(root: &Path, canon: Option<&Path>, path: &Path) -> PathBuf {
    match canon {
        Some(c) if c != root && !path.starts_with(root) => match path.strip_prefix(c) {
            Ok(rel) => root.join(rel),
            Err(_) => path.to_path_buf(),
        },
        _ => path.to_path_buf(),
    }
}

/// Классифицирует пачку событий `notify`.
pub fn classify(root: &Path, canon: Option<&Path>, res: &DebounceEventResult) -> Vec<Signal> {
    let events = match res {
        Ok(events) => events,
        Err(errs) => {
            // Любая ошибка — перезапуск наблюдателя: после фатальных ошибок notify (Windows)
            // сам снимает слежение, а события могли потеряться.
            for e in errs {
                eprintln!("[library] ошибка слежения: {e}");
            }
            return if errs.is_empty() {
                Vec::new()
            } else {
                vec![Signal::Restart]
            };
        }
    };
    let mut out = Vec::new();
    let mut cache = HiddenCache::new();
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
        for raw in &ev.paths {
            let p = &normalize_event_path(root, canon, raw);
            if !is_relevant_with(root, p, cfg!(windows), &mut cache, &has_hidden_attrs) {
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
            Signal::Restart => {}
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
    // Обновления применяются только если вся пачка проверена: иначе при эскалации до полного
    // пересчёта `known` уже содержал бы новые значения и изменение потерялось бы.
    let mut updates: Vec<(TrackId, (u64, u64))> = Vec::new();
    for p in paths {
        let id = path_to_id(p)?;
        let old = *known.get(&id)?;
        let meta = std::fs::metadata(p).ok()?;
        if !meta.is_file() {
            return None;
        }
        let new = (meta.len(), mtime_ms(meta.modified()));
        if new != old {
            out.push(make_track(id.clone(), new.0, meta.modified()));
            updates.push((id, new));
        }
    }
    known.extend(updates);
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
    let canon = root_buf.canonicalize().ok().filter(|c| *c != root_buf);
    let config = DebounceConfig::default().with_timeout(debounce);
    let mut debouncer = new_debouncer_opt::<_, RecommendedWatcher, NoCache>(
        config,
        move |res: DebounceEventResult| {
            for s in classify(&handler_root, canon.as_deref(), &res) {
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
    health: RootHealth,
    backoff: RestartBackoff,
}

impl<S: Sink> Supervisor<'_, S> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Корень недоступен: объявляем (один раз) и переходим к опросу.
    fn enter_unavailable(&mut self) {
        self.watcher = None;
        self.pending = None;
        if !self.announced_unavailable && !self.cancelled() {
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

    /// Тихий перезапуск наблюдателя через `delay` (корень на месте, ничего не объявляем).
    fn schedule_restart(&mut self, delay: Duration) {
        self.watcher = None;
        self.pending = None;
        self.mode = Mode::Unavailable {
            next_poll: Instant::now() + delay,
        };
    }

    fn try_restore<F>(&mut self, tx: &Sender<Signal>, start: F)
    where
        F: FnOnce(&Path, Duration, Sender<Signal>) -> Result<Watcher, notify::Error>,
    {
        let res = check_root(&self.root);
        match self.health.observe(res.as_ref().err()) {
            RootVerdict::Unavailable => {
                if let Err(e) = &res {
                    eprintln!("[library] корень недоступен: {e}");
                }
                self.enter_unavailable();
                return;
            }
            RootVerdict::Available => {
                match start(&self.root, self.timing.debounce, tx.clone()) {
                    Ok(w) => {
                        self.watcher = Some(w);
                        self.mode = Mode::Watching;
                        // Пересчёт после старта наблюдателя: ничего не теряем между ними.
                        self.pending = Some(Pending::immediate(Instant::now(), &self.timing));
                        return;
                    }
                    Err(e) => {
                        // Корень на месте, но слежение не стартовало: библиотеку всё равно
                        // пересчитываем (и снимаем `rootAvailable: false`), а повторы старта
                        // идут по backoff.
                        eprintln!("[library] слежение не запущено: {e}");
                        let now = Instant::now();
                        let delay = self.backoff.next(now, &self.timing);
                        self.mode = Mode::Unavailable {
                            next_poll: now + delay,
                        };
                        self.process(Pending::immediate(now, &self.timing));
                        self.pending = None;
                        return;
                    }
                }
            }
            RootVerdict::Transient => {}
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
        match rescan(&self.root, &self.known, &self.tree) {
            Ok((d, known)) => {
                self.health.observe(None);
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
            Err(e) => {
                if self.health.observe(Some(&e)) == RootVerdict::Unavailable {
                    eprintln!("[library] корень недоступен: {e}");
                    self.enter_unavailable();
                } else {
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
    }

    fn handle_signal(&mut self, signal: Signal) {
        // В режиме недоступности/перезапуска события не нужны: пересчёт будет после старта.
        if !matches!(self.mode, Mode::Watching) {
            return;
        }
        if matches!(signal, Signal::Restart) {
            // Наблюдатель мог быть снят: проверяем корень и перезапускаем с ограничением частоты.
            let res = check_root(&self.root);
            if self.health.observe(res.as_ref().err()) == RootVerdict::Unavailable {
                self.enter_unavailable();
            } else {
                let delay = self.backoff.next(Instant::now(), &self.timing);
                eprintln!("[library] перезапуск слежения через {delay:?}");
                self.schedule_restart(delay);
            }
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
                        self.try_restore(tx, start_watcher);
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
        health: RootHealth::default(),
        backoff: RestartBackoff::default(),
    };
    // Первая попытка запуска — сразу; при неудаче дальше работает опрос.
    sup.try_restore(&tx, start_watcher);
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
    use crate::library::scan::{empty_tree, scan_tree};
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
        rescan(root, known, &empty_tree(root)).unwrap()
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
        let e = rescan(&root, &prev5, &empty_tree(&root)).unwrap_err();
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
            restart_min: Duration::from_secs(2),
            restart_max: Duration::from_secs(30),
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
        let cls = |events: Vec<DebouncedEvent>| classify(&root, None, &Ok(events));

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
        // Любая ошибка наблюдателя (в том числе Io на Windows) — перезапуск.
        let err = |e: notify::Error| classify(&root, None, &Err(vec![e]));
        assert_eq!(err(notify::Error::generic("x")), [Signal::Restart]);
        assert_eq!(err(notify::Error::path_not_found()), [Signal::Restart]);
        assert_eq!(err(notify::Error::watch_not_found()), [Signal::Restart]);
        let io = notify::Error::io(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert_eq!(err(io), [Signal::Restart]);
        // Серия ошибок в одной пачке — один сигнал.
        assert_eq!(
            classify(
                &root,
                None,
                &Err(vec![
                    notify::Error::generic("a"),
                    notify::Error::generic("b")
                ])
            ),
            [Signal::Restart]
        );
    }

    #[test]
    fn root_health_decisions() {
        use RootVerdict::*;
        let e = |c| AppError::new(c, "x");
        let run = |seq: &[Option<AppErrorCode>]| {
            let mut h = RootHealth::default();
            seq.iter()
                .map(|c| h.observe(c.map(e).as_ref()))
                .collect::<Vec<_>>()
        };
        use AppErrorCode::*;
        assert_eq!(run(&[None]), [Available]);
        assert_eq!(run(&[Some(NotFound)]), [Unavailable]);
        assert_eq!(run(&[Some(NotADirectory)]), [Unavailable]);
        assert_eq!(run(&[Some(PermissionDenied)]), [Unavailable]);
        // Три подряд Io — недоступность; успех между ними сбрасывает счётчик.
        assert_eq!(
            run(&[Some(Io), Some(Io), Some(Io), Some(Io)]),
            [Transient, Transient, Unavailable, Unavailable]
        );
        assert_eq!(
            run(&[Some(Io), Some(Io), None, Some(Io), Some(Io)]),
            [Transient, Transient, Available, Transient, Transient]
        );
        // После недоступности успех возвращает Available.
        assert_eq!(
            run(&[Some(Io), Some(Io), Some(Io), None]),
            [Transient, Transient, Unavailable, Available]
        );
    }

    #[test]
    fn restart_backoff_is_exponential_and_capped() {
        let t = Timing {
            restart_min: Duration::from_secs(2),
            restart_max: Duration::from_secs(30),
            ..FAST
        };
        let secs = |s: u64| Duration::from_secs(s);
        let d = |n| restart_delay(n, t.restart_min, t.restart_max);
        assert_eq!(
            [d(0), d(1), d(2), d(3), d(4)],
            [secs(2), secs(2), secs(4), secs(8), secs(16)]
        );
        assert_eq!([d(5), d(6), d(100)], [secs(30), secs(30), secs(30)]);

        let t0 = Instant::now();
        let mut b = RestartBackoff::default();
        // Серия ошибок: 2, 4, 8 с.
        assert_eq!(b.next(t0, &t), secs(2));
        assert_eq!(b.next(t0 + secs(2), &t), secs(4));
        assert_eq!(b.next(t0 + secs(6), &t), secs(8));
        // Долгая тишина (>= restart_max) — серия начинается заново.
        assert_eq!(b.next(t0 + secs(100), &t), secs(2));
    }

    #[test]
    fn restart_backoff_stays_at_ceiling_and_resets_after_calm() {
        let t = Timing {
            restart_min: Duration::from_secs(2),
            restart_max: Duration::from_secs(30),
            ..FAST
        };
        let secs = |s: u64| Duration::from_secs(s);
        let mut b = RestartBackoff::default();
        let mut now = Instant::now();
        let mut got = Vec::new();
        // Постоянная ошибка: каждая новая — сразу после запланированного перезапуска.
        for _ in 0..9 {
            let d = b.next(now, &t);
            got.push(d);
            now += d;
        }
        assert_eq!(got, [2, 4, 8, 16, 30, 30, 30, 30, 30].map(secs).to_vec());
        // Спокойный период меньше restart_max после запланированного перезапуска — серия жива.
        now += secs(29);
        assert_eq!(b.next(now, &t), secs(30));
        // Ровно restart_max спокойной работы — серия сбрасывается.
        now += secs(30) + secs(30);
        assert_eq!(b.next(now, &t), secs(2));
    }

    #[test]
    fn modified_check_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        let (a, b) = (root.join("a.mp3"), root.join("b.mp3"));
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();
        let mut known = state(&root);
        let before = known.clone();
        // a изменён, b удалён: пачка эскалирует до полного пересчёта, known не тронут.
        fs::write(&a, b"changed!").unwrap();
        fs::remove_file(&b).unwrap();
        let paths = HashSet::from([a.clone(), b.clone()]);
        assert_eq!(check_modified(&mut known, &paths), None);
        assert_eq!(known, before);
        // Полный пересчёт увидит изменение a.
        let (d, _) = rescan(&root, &known, &empty_tree(&root)).unwrap();
        assert_eq!(d.modified.len(), 1);
    }

    #[test]
    fn unreadable_subfolder_does_not_remove_its_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::create_dir_all(root.join("A/deep")).unwrap();
        fs::create_dir(root.join("B")).unwrap();
        fs::write(root.join("A/deep/x.mp3"), b"x").unwrap();
        fs::write(root.join("A/y.mp3"), b"x").unwrap();
        fs::write(root.join("B/z.mp3"), b"x").unwrap();
        let first = scan_tree(&root).unwrap();
        let known = known_from(&first.tracks);

        let before = first.tree.clone();
        // Эмулируем нечитаемую папку A/deep: ошибки обхода нельзя вызвать переносимо
        // (права не действуют под root), поэтому проверяем слияние напрямую.
        let unreadable = vec![root.join("A/deep")];
        // Новый обход без A/deep (как будто её не прочли) и с новым файлом в B.
        fs::remove_dir_all(root.join("A/deep")).unwrap();
        fs::write(root.join("B/new.mp3"), b"x").unwrap();
        let mut res = scan_tree(&root).unwrap();
        res.tracks.retain(|t| !under_any(&unreadable, &t.id));
        let tree = merge_unreadable(&before, Some(res.tree), &unreadable).unwrap();
        // Поддерево A/deep сохранено, остальное свежее.
        let a = tree.folders.iter().find(|f| f.name == "A").unwrap();
        assert_eq!(a.folders.len(), 1);
        assert_eq!(a.folders[0].name, "deep");
        assert_eq!(a.folders[0].files.len(), 1);
        assert_eq!(a.files.len(), 1);
        let b = tree.folders.iter().find(|f| f.name == "B").unwrap();
        assert_eq!(b.files.len(), 2);
        let (d, _) = diff(&known, tree, res.tracks);
        // Без поправки на непрочитанные папки x.mp3 попал бы в removed.
        assert_eq!(d.removed.len(), 1);
        assert!(under_any(&unreadable, &d.removed[0]));

        // Если новая сторона вообще пуста для родителя, цепочка папок воссоздаётся.
        let mut only = before.clone();
        only.folders.retain(|f| f.name == "B");
        let t2 = merge_unreadable(&before, Some(only), &unreadable).unwrap();
        let a2 = t2.folders.iter().find(|f| f.name == "A").unwrap();
        assert_eq!(a2.folders[0].name, "deep");
        assert!(a2.files.is_empty());
    }

    fn track_of(path: &Path, size: u64) -> Track {
        make_track(
            path_to_id(path).unwrap(),
            size,
            Ok(std::time::UNIX_EPOCH + Duration::from_secs(1)),
        )
    }

    fn tree_ids(n: &FolderNode, out: &mut Vec<String>) {
        out.extend(n.files.iter().cloned());
        for f in &n.folders {
            tree_ids(f, out);
        }
    }

    fn assert_tree_invariant(d: &Diff, known: &Known) {
        let mut ids = Vec::new();
        tree_ids(&d.tree, &mut ids);
        for id in ids {
            assert!(
                known.contains_key(&id) || d.added.iter().any(|t| t.id == id),
                "в дереве id без трека: {id}"
            );
        }
    }

    fn node(root: &Path, rel: &str, files: &[&str], folders: Vec<FolderNode>) -> FolderNode {
        let p = root.join(rel);
        FolderNode {
            name: rel.to_string(),
            path: path_to_id(&p).unwrap(),
            folders,
            files: files
                .iter()
                .map(|f| path_to_id(&root.join(f)).unwrap())
                .collect(),
        }
    }

    #[test]
    fn root_file_metadata_error_does_not_freeze_library() {
        let root = Path::new("/lib");
        let (a, bad, new) = (
            root.join("a.mp3"),
            root.join("bad.mp3"),
            root.join("new.mp3"),
        );
        let known = Known::from([
            (path_to_id(&a).unwrap(), (1, 1000)),
            (path_to_id(&bad).unwrap(), (1, 1000)),
        ]);
        let prev = FolderNode {
            name: "lib".into(),
            path: "/lib".into(),
            folders: vec![],
            files: vec![path_to_id(&a).unwrap(), path_to_id(&bad).unwrap()],
        };
        let mut tree = prev.clone();
        tree.files.push(path_to_id(&new).unwrap());
        // bad.mp3 известен, new.mp3 нет; у обоих ошибка метаданных, в tracks их нет.
        let res = ScanResult {
            tree,
            tracks: vec![track_of(&a, 1)],
            unreadable: vec![],
            unreadable_files: vec![path_to_id(&bad).unwrap(), path_to_id(&new).unwrap()],
        };
        let (d, now) = apply_scan(res, &known, &prev);
        // Известный нечитаемый файл сохранён, неизвестный пропущен, библиотека не заморожена.
        assert!(d.removed.is_empty());
        assert!(d.added.is_empty());
        assert!(now.contains_key(&path_to_id(&bad).unwrap()));
        assert_eq!(d.tree.files, prev.files);
        assert_tree_invariant(&d, &now);
    }

    #[test]
    fn new_unreadable_dir_is_not_in_tree_and_known_one_is_kept() {
        let root = Path::new("/lib");
        let (a, new_in, old_in) = (
            root.join("a.mp3"),
            root.join("fresh/x.mp3"),
            root.join("old/y.mp3"),
        );
        let known = Known::from([
            (path_to_id(&a).unwrap(), (1, 1000)),
            (path_to_id(&old_in).unwrap(), (1, 1000)),
        ]);
        let prev = FolderNode {
            name: "lib".into(),
            path: "/lib".into(),
            folders: vec![node(root, "old", &["old/y.mp3"], vec![])],
            files: vec![path_to_id(&a).unwrap()],
        };
        // Новая папка fresh прочитана частично (x.mp3 попал в дерево), old не прочитана совсем.
        let mut tree = prev.clone();
        tree.folders.clear();
        tree.folders
            .push(node(root, "fresh", &["fresh/x.mp3"], vec![]));
        let res = ScanResult {
            tree,
            tracks: vec![track_of(&a, 1), track_of(&new_in, 1)],
            // Как у настоящего обхода: нормализованные пути (на Windows `/lib` получает букву
            // текущего диска, D-17).
            unreadable: vec![
                normalize_path(&root.join("fresh")),
                normalize_path(&root.join("old")),
            ],
            unreadable_files: vec![],
        };
        let (d, now) = apply_scan(res, &known, &prev);
        let mut ids = Vec::new();
        tree_ids(&d.tree, &mut ids);
        assert!(!d.tree.folders.iter().any(|f| f.path.ends_with("fresh")));
        assert!(d.tree.folders.iter().any(|f| f.path.ends_with("old")));
        assert!(d.added.is_empty());
        assert!(d.removed.is_empty());
        assert!(now.contains_key(&path_to_id(&old_in).unwrap()));
        assert_tree_invariant(&d, &now);
    }

    #[test]
    fn hidden_check_is_cached_per_batch_and_skips_supported_files() {
        use std::cell::Cell;
        let root = Path::new("/lib");
        let calls = Cell::new(0usize);
        let hidden = |_: &Path| {
            calls.set(calls.get() + 1);
            false
        };
        let mut cache = HiddenCache::new();
        for f in ["A/B/1.mp3", "A/B/2.mp3", "A/B/3.flac", "A/4.wav"] {
            assert!(is_relevant_with(
                root,
                &root.join(f),
                true,
                &mut cache,
                &hidden
            ));
        }
        // Проверены только папки A и A/B, по одному разу; сами файлы не проверялись.
        assert_eq!(calls.get(), 2);
        // Скрытая папка отсекает всё под ней (результат тоже кэшируется).
        let h = |p: &Path| p.ends_with("Hid");
        assert!(!is_relevant_with(
            root,
            &root.join("Hid/x.mp3"),
            true,
            &mut cache,
            &h
        ));
        assert!(!is_relevant_with(
            root,
            &root.join("Hid/y.mp3"),
            true,
            &mut cache,
            &h
        ));
        // Без `check_attrs` проверка не вызывается.
        let n = calls.get();
        assert!(is_relevant_with(
            root,
            &root.join("Z/q.mp3"),
            false,
            &mut cache,
            &hidden
        ));
        assert_eq!(calls.get(), n);
    }

    #[test]
    fn failed_watcher_start_still_rescans_and_clears_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let t = Timing {
            restart_min: Duration::from_secs(5),
            restart_max: Duration::from_secs(30),
            ..FAST
        };
        let cancel = AtomicBool::new(false);
        let (ctx, changes) = mpsc::channel();
        let (mtx, _modified) = mpsc::channel();
        let mut sink = ChanSink {
            changes: ctx,
            modified: mtx,
        };
        let mut sup = Supervisor {
            root: root.clone(),
            cancel: &cancel,
            timing: t,
            sink: &mut sink,
            tree: empty_tree(&root),
            known: Known::new(),
            announced_unavailable: true,
            watcher: None,
            pending: None,
            mode: Mode::Unavailable {
                next_poll: Instant::now(),
            },
            health: RootHealth::default(),
            backoff: RestartBackoff::default(),
        };
        let (tx, _rx) = mpsc::channel::<Signal>();
        let fail = |_: &Path, _: Duration, _: Sender<Signal>| {
            Err(notify::Error::generic("тест: старт не удался"))
        };
        let before = Instant::now();
        sup.try_restore(&tx, fail);
        let c = changes.try_recv().unwrap();
        assert!(c.root_available);
        assert_eq!(c.added.len(), 1);
        assert!(!sup.announced_unavailable);
        assert!(sup.watcher.is_none());
        // Повтор старта отложен по backoff, а не по poll.
        match sup.mode {
            Mode::Unavailable { next_poll } => {
                assert!(next_poll >= before + Duration::from_secs(5));
            }
            Mode::Watching => panic!("наблюдатель не должен считаться запущенным"),
        }
        // Повторная попытка: пересчёт ничего не меняет, повторных событий нет, задержка растёт.
        sup.try_restore(&tx, fail);
        assert!(changes.try_recv().is_err());
        match sup.mode {
            Mode::Unavailable { next_poll } => {
                assert!(next_poll >= before + Duration::from_secs(10));
            }
            Mode::Watching => panic!("наблюдатель не должен считаться запущенным"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn rescan_keeps_tracks_of_unreadable_dir() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = normalize_path(dir.path());
        fs::create_dir(root.join("locked")).unwrap();
        fs::write(root.join("locked/x.mp3"), b"x").unwrap();
        fs::write(root.join("a.mp3"), b"x").unwrap();
        let first = scan_tree(&root).unwrap();
        let known = known_from(&first.tracks);
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        // Под root права не действуют: тогда тест нечего проверять.
        let effective = fs::read_dir(root.join("locked")).is_err();
        let res = rescan(&root, &known, &first.tree);
        fs::set_permissions(root.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        if effective {
            let (d, now) = res.unwrap();
            assert!(d.removed.is_empty(), "removed: {:?}", d.removed);
            assert_eq!(now.len(), 2);
            assert!(d.tree.folders.iter().any(|f| f.name == "locked"));
        }
    }

    #[test]
    fn hidden_system_names_and_event_paths() {
        assert!(is_windows_system_name("$RECYCLE.BIN"));
        assert!(is_windows_system_name("$Recycle.Bin"));
        assert!(is_windows_system_name("System Volume Information"));
        assert!(is_windows_system_name("system volume information"));
        assert!(!is_windows_system_name("Music"));

        let root = Path::new("/lib");
        // Путь события через canonicalize(root) приводится к корню.
        let canon = Path::new("/private/lib");
        assert_eq!(
            normalize_event_path(root, Some(canon), Path::new("/private/lib/a/b.mp3")),
            Path::new("/lib/a/b.mp3")
        );
        assert_eq!(
            normalize_event_path(root, Some(canon), Path::new("/lib/a.mp3")),
            Path::new("/lib/a.mp3")
        );
        assert_eq!(
            normalize_event_path(root, None, Path::new("/x/a.mp3")),
            Path::new("/x/a.mp3")
        );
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
        restart_min: Duration::from_millis(100),
        restart_max: Duration::from_millis(800),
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
        // Скрытый компонент в любом месте пути под корнем.
        assert!(!is_relevant(&root, &root.join("Music/.cache/deep/a.mp3")));
        assert!(!is_relevant(&root, &root.join(".Trashes")));
        assert!(is_relevant(&root, &root.join("Vol.2")));
        assert!(is_relevant(&root, &root));
    }
}
