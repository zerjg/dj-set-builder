//! Фоновая загрузка тегов (LIB-04, NFR-02). Файлы только читаются (NFR-06).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use rayon::prelude::*;
use rayon::ThreadPool;

use crate::model::Track;

/// Максимальный размер пачки событий.
pub const BATCH_SIZE: usize = 200;
/// Минимальный интервал между событиями (~10 в секунду).
pub const BATCH_INTERVAL: Duration = Duration::from_millis(100);

/// Пул для чтения тегов: `max(1, ядра - 1)` потоков (NFR-02).
pub fn build_pool() -> Option<Arc<ThreadPool>> {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    rayon::ThreadPoolBuilder::new()
        .num_threads(cores.saturating_sub(1).max(1))
        .thread_name(|i| format!("library-tags-{i}"))
        .build()
        .map(Arc::new)
        .map_err(|e| eprintln!("[library] не удалось создать пул тегов: {e}"))
        .ok()
}

fn clean(s: Option<impl AsRef<str>>) -> Option<String> {
    let s = s?;
    let t = s.as_ref().trim();
    (!t.is_empty()).then(|| t.to_owned())
}

fn parse_bpm(s: &str) -> Option<f64> {
    let v: f64 = s.trim().replace(',', ".").parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

fn tag_bpm(tag: &Tag) -> Option<f64> {
    [ItemKey::Bpm, ItemKey::IntegerBpm]
        .into_iter()
        .find_map(|k| tag.get_string(k).and_then(parse_bpm))
}

/// Читает теги и свойства файла. Любая ошибка (в том числе паника парсера) — `None`.
pub fn read_tags(path: &Path) -> Option<Tagged> {
    catch_unwind(AssertUnwindSafe(|| read_tags_inner(path)))
        .ok()
        .flatten()
}

/// Прочитанные метаданные файла.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tagged {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration: Option<f64>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
}

fn read_tags_inner(path: &Path) -> Option<Tagged> {
    let opts = ParseOptions::new()
        .read_cover_art(false)
        .parsing_mode(ParsingMode::Relaxed);
    let file = Probe::open(path).ok()?.options(opts).read().ok()?;
    let secs = file.properties().duration().as_secs_f64();
    let mut out = Tagged {
        duration: (secs > 0.0).then_some(secs),
        ..Tagged::default()
    };
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        out.title = clean(tag.title());
        out.artist = clean(tag.artist());
        out.bpm = tag_bpm(tag);
        out.key = clean(tag.get_string(ItemKey::InitialKey));
    }
    Some(out)
}

/// macOS: `SF_DATALESS` в `st_flags` — содержимое файла не лежит на диске (iCloud, File Provider).
#[cfg(any(target_os = "macos", test))]
pub const SF_DATALESS: u32 = 0x4000_0000;
/// Windows: `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`.
#[cfg(any(windows, test))]
pub const WIN_ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
/// Windows: `FILE_ATTRIBUTE_RECALL_ON_OPEN`.
#[cfg(any(windows, test))]
pub const WIN_ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
/// Windows: `FILE_ATTRIBUTE_OFFLINE`.
#[cfg(any(windows, test))]
pub const WIN_ATTR_OFFLINE: u32 = 0x0000_1000;

/// macOS: файл без локальной копии (по флагам `st_flags`).
#[cfg(any(target_os = "macos", test))]
pub fn is_dataless_flags(st_flags: u32) -> bool {
    st_flags & SF_DATALESS != 0
}

/// Windows: файл-заглушка облака (OneDrive «файлы по запросу» и т. п.), чтение которого
/// запустит скачивание.
#[cfg(any(windows, test))]
pub fn is_cloud_attrs(attrs: u32) -> bool {
    attrs & (WIN_ATTR_RECALL_ON_DATA_ACCESS | WIN_ATTR_RECALL_ON_OPEN | WIN_ATTR_OFFLINE) != 0
}

/// Файла нет на диске (облако, LIB-04): теги не читаем, чтобы не запускать скачивание.
/// Смотрим только метаданные, файл не открывается.
pub fn is_cloud_only(meta: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        is_dataless_flags(meta.st_flags())
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        is_cloud_attrs(meta.file_attributes())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

/// Копия трека с заполненными тегами. `None`, если теги отправлять не нужно: файл облачный
/// (LIB-04), его не удалось прочитать (заблокирован, битый, удалён во время чтения) —
/// иначе UI затёр бы уже известные теги пустыми. Успешно прочитанный файл без тегов даёт `Some`.
pub fn with_tags(track: &Track) -> Option<Track> {
    let path = Path::new(&track.path);
    let meta = std::fs::metadata(path).ok()?;
    if is_cloud_only(&meta) {
        return None;
    }
    let m = read_tags(path)?;
    let mut t = track.clone();
    t.title = m.title;
    t.artist = m.artist;
    t.duration = m.duration;
    t.bpm = m.bpm;
    t.key = m.key;
    Some(t)
}

/// Читает теги всех `tracks` в пуле и отдаёт пачки в `emit` (в вызывающем потоке).
/// Блокирует до завершения или отмены. Пачка уходит при накоплении `BATCH_SIZE` треков
/// либо раз в `BATCH_INTERVAL`, если есть что отправить.
pub fn load_meta(
    pool: &Arc<ThreadPool>,
    tracks: Vec<Track>,
    cancel: &Arc<AtomicBool>,
    mut emit: impl FnMut(Vec<Track>),
) {
    if tracks.is_empty() {
        return;
    }
    let (tx, rx) = mpsc::channel::<Track>();
    let producer_cancel = Arc::clone(cancel);
    pool.spawn(move || {
        tracks.par_iter().for_each_with(tx, |tx, t| {
            if producer_cancel.load(Ordering::Relaxed) {
                return;
            }
            if let Some(t) = with_tags(t) {
                let _ = tx.send(t);
            }
        });
    });

    let mut batch: Vec<Track> = Vec::with_capacity(BATCH_SIZE);
    let mut last_emit: Option<Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let since_emit = last_emit.map_or(BATCH_INTERVAL, |t| t.elapsed());
        let wait = BATCH_INTERVAL
            .saturating_sub(since_emit)
            .max(Duration::from_millis(5));
        match rx.recv_timeout(wait) {
            Ok(t) => batch.push(t),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let due = last_emit.is_none_or(|t| t.elapsed() >= BATCH_INTERVAL);
        if !batch.is_empty() && (batch.len() >= BATCH_SIZE || due) {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            emit(std::mem::take(&mut batch));
            last_emit = Some(Instant::now());
        }
    }
    if !batch.is_empty() && !cancel.load(Ordering::Relaxed) {
        emit(batch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::path::normalize_path;
    use crate::library::scan::scan_tree;
    use std::collections::HashMap;

    fn fixtures() -> std::path::PathBuf {
        normalize_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/library"))
    }

    fn tagged(rel: &str) -> Tagged {
        read_tags(&fixtures().join(rel)).unwrap_or_else(|| panic!("не прочитан {rel}"))
    }

    #[test]
    fn reads_tags() {
        let m = tagged("Tagged.mp3");
        assert_eq!(m.title.as_deref(), Some("Тестовый трек"));
        assert_eq!(m.artist.as_deref(), Some("Тест Артист"));
        assert_eq!(m.bpm, Some(128.0));
        assert_eq!(m.key.as_deref(), Some("Am"));
        let d = m.duration.unwrap();
        assert!((d - 2.0).abs() < 0.2, "duration {d}");
    }

    #[test]
    fn reads_untagged_and_all_formats() {
        for rel in [
            "Track 2.mp3",
            "Разогрев/01 Intro.wav",
            "Разогрев/02 Медленный.flac",
            "Разогрев/Вложенная папка/Deep.m4a",
            "Peak Time/Track 2.aiff",
            "Peak Time/Track 10.ogg",
            "Peak Time/Lossless.m4a",
            "Peak Time/Raw.aac",
        ] {
            let m = tagged(rel);
            assert!(m.title.is_none() && m.artist.is_none(), "{rel}");
            assert!(m.bpm.is_none() && m.key.is_none(), "{rel}");
            let d = m
                .duration
                .unwrap_or_else(|| panic!("нет длительности {rel}"));
            assert!((d - 1.0).abs() < 0.25, "{rel}: {d}");
        }
    }

    #[test]
    fn broken_file_does_not_fail() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("broken.mp3");
        std::fs::write(&p, b"definitely not audio").unwrap();
        let _ = read_tags(&p); // не паникует
        assert!(read_tags(&dir.path().join("missing.flac")).is_none());
    }

    #[test]
    fn unreadable_files_yield_no_meta() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone.mp3");
        let garbage = dir.path().join("broken.mp3");
        std::fs::write(&garbage, b"definitely not audio").unwrap();
        let mk = |p: &Path| {
            let id = p.to_string_lossy().into_owned();
            Track {
                id: id.clone(),
                path: id,
                size: 1,
                mtime: 1,
                source: crate::model::TrackSource::Library,
                title: Some("Старое".into()),
                artist: None,
                duration: None,
                bpm: None,
                key: None,
                status: crate::model::TrackStatus::Ok,
            }
        };
        assert!(with_tags(&mk(&missing)).is_none());
        assert!(with_tags(&mk(&garbage)).is_none());

        // В пачку не попадают ни такие треки, ни читаемые «без тегов» не теряются.
        let pool = build_pool().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let ok = fixtures().join("Track 2.mp3");
        let mut got: Vec<Track> = Vec::new();
        load_meta(
            &pool,
            vec![mk(&missing), mk(&garbage), mk(&ok)],
            &cancel,
            |b| got.extend(b),
        );
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].path, ok.to_string_lossy());
        assert!(
            got[0].title.is_none(),
            "читаемый файл без тегов отправляется чистым"
        );
        assert!(got[0].duration.is_some());
    }

    #[test]
    fn cloud_predicates() {
        assert!(is_dataless_flags(0x4000_0000));
        assert!(is_dataless_flags(0x4000_0000 | 0x20));
        assert!(!is_dataless_flags(0x20));
        assert!(!is_dataless_flags(0));
        assert!(is_cloud_attrs(0x0040_0000));
        assert!(is_cloud_attrs(0x0004_0000 | 0x20));
        assert!(is_cloud_attrs(0x0000_1000));
        assert!(!is_cloud_attrs(0x20));
        assert!(!is_cloud_attrs(0x2 | 0x4));
    }

    #[test]
    fn local_files_are_not_cloud_only() {
        let m = std::fs::metadata(fixtures().join("Tagged.mp3")).unwrap();
        assert!(!is_cloud_only(&m));
    }

    #[test]
    fn bpm_parsing_and_cleaning() {
        assert_eq!(parse_bpm(" 127.5 "), Some(127.5));
        assert_eq!(parse_bpm("128,5"), Some(128.5));
        assert_eq!(parse_bpm("abc"), None);
        assert_eq!(parse_bpm("0"), None);
        assert_eq!(clean(Some("  ")), None);
        assert_eq!(clean(Some(" x ")), Some("x".to_owned()));
    }

    #[test]
    fn load_meta_batches_all_tracks() {
        let scan = scan_tree(&fixtures()).unwrap();
        let pool = build_pool().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut got: HashMap<String, Track> = HashMap::new();
        let mut batches = 0;
        load_meta(&pool, scan.tracks.clone(), &cancel, |b| {
            batches += 1;
            for t in b {
                got.insert(t.id.clone(), t);
            }
        });
        assert!(batches >= 1);
        assert_eq!(got.len(), scan.tracks.len());
        assert!(got.values().all(|t| t.duration.is_some()));
        let tagged = got.values().find(|t| t.id.ends_with("Tagged.mp3")).unwrap();
        assert_eq!(tagged.bpm, Some(128.0));
    }

    #[test]
    fn load_meta_stops_on_cancel() {
        let scan = scan_tree(&fixtures()).unwrap();
        let pool = build_pool().unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        let mut n = 0;
        load_meta(&pool, scan.tracks, &cancel, |b| n += b.len());
        assert_eq!(n, 0);
    }
}
