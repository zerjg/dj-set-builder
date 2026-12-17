//! Пики: очередь расчёта, декодирование, кэш (§9.2, NFR-02, TRK-02, TRK-05). Команды — контракт в `super`.
//!
//! Устройство:
//! - `request_peaks(Visible)`: id, уже лежащие в LRU, отдаются сразу событием `peaks:ready`; id с
//!   запомненной ошибкой — сразу `peaks:error`; остальные ставятся в начало очереди. Дисковый кэш
//!   проверяет воркер (в фоне, не в главном потоке).
//! - `request_peaks(Background)`: заменяет фоновую очередь. Попадания в LRU и запомненные ошибки
//!   пропускаются. Попадание в дисковый кэш в фоновой задаче НЕ порождает событие (UI запросит
//!   видимые сам, а десятки тысяч событий перегрузили бы IPC); событие приходит, когда пики
//!   реально посчитаны либо когда за время расчёта id запросили как видимый. Ошибки фоновых задач
//!   событий не дают: они запоминаются по ключу файла (кроме `Io` — сбой временный) и отдаются
//!   при `Visible`-запросе.
//! - воркеры: `max(1, ядра - 1)` потоков, общая очередь + `Condvar`; видимые раньше фоновых; при
//!   двух и более воркерах первый берёт только видимые; один id не считается дважды одновременно.
//!   Потоки работают с пониженным приоритетом (macOS QoS utility, Windows режим фона); воркер видимых — обычного приоритета.

mod cache;
mod compute;
mod queue;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use tauri::Manager;
use tauri_specta::Event;

use super::{Peaks, PeaksErrorEvent, PeaksErrorReason, PeaksPriority, PEAK_COLUMNS};
use crate::model::{AppError, AppErrorCode, TrackId};

use cache::Lru;
use queue::Queue;

/// Максимум записей в дисковом кэше (§9.2); лишние старые удаляются при запуске.
const MAX_CACHE_ENTRIES: usize = 50_000;
/// Размер памяти запомненных ошибок.
const ERRORS_CAPACITY: usize = 20_000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Inner {
    queue: Queue,
    /// Ключ файла (путь + размер + mtime) вместе с пиками: устаревшая запись — промах.
    lru: Lru<(u64, Peaks)>,
    /// Запомненные ошибки расчёта по ключу файла («негативный кэш»).
    errors: Lru<(u64, PeaksErrorReason)>,
}

struct Shared {
    app: tauri::AppHandle,
    cache_dir: Option<PathBuf>,
    inner: Mutex<Inner>,
    cv: Condvar,
    /// Первый воркер обслуживает только видимые (если воркеров больше одного).
    dedicated_visible: bool,
}

#[derive(Clone)]
struct PeaksState(Arc<Shared>);

/// Результат обработки одной задачи.
enum Outcome {
    /// Взято с диска.
    Hit,
    /// Посчитано (и записано в кэш, если получилось).
    Computed,
}

/// Ошибка задачи и ключ файла (если успели узнать) для негативного кэша.
type Failure = (PeaksErrorReason, Option<u64>);

fn pool_size() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    cores.saturating_sub(1).max(1)
}

/// Приоритет потока расчёта: воркер видимых — обычный (macOS: user-initiated), фоновые —
/// пониженный (macOS: utility; Windows: режим фона, снижает и приоритет ввода-вывода): пики не
/// должны отбирать CPU и диск у звука и UI (NFR-02/03).
fn set_thread_priority(foreground: bool) {
    #[cfg(target_os = "macos")]
    {
        let class = if foreground {
            libc::qos_class_t::QOS_CLASS_USER_INITIATED
        } else {
            libc::qos_class_t::QOS_CLASS_UTILITY
        };
        // SAFETY: вызов без указателей, действует только на текущий поток.
        unsafe {
            libc::pthread_set_qos_class_self_np(class, 0);
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        if !foreground {
            // SAFETY: псевдодескриптор текущего потока, ничего не освобождаем.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            }
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = foreground;
    }
}

/// Инициализация очереди и пула расчёта пиков, кэша (`app.manage(...)`, фоновые потоки).
pub fn init(app: &tauri::AppHandle) {
    let cache_dir = match app.path().app_cache_dir() {
        Ok(d) => Some(d.join("peaks")),
        Err(e) => {
            eprintln!("[peaks] нет папки кэша, пики без дискового кэша: {e}");
            None
        }
    };
    let n = pool_size();
    let shared = Arc::new(Shared {
        app: app.clone(),
        cache_dir: cache_dir.clone(),
        inner: Mutex::new(Inner {
            queue: Queue::default(),
            lru: Lru::new(cache::LRU_CAPACITY),
            errors: Lru::new(ERRORS_CAPACITY),
        }),
        cv: Condvar::new(),
        dedicated_visible: n > 1,
    });
    for i in 0..n {
        let sh = shared.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("peaks-{i}"))
            .spawn(move || worker(sh, i == 0));
        if let Err(e) = spawned {
            eprintln!("[peaks] не удалось запустить воркер: {e}");
        }
    }
    if let Some(dir) = cache_dir {
        let _ = std::thread::Builder::new()
            .name("peaks-trim".into())
            .spawn(move || {
                set_thread_priority(false);
                let removed = cache::trim(&dir, MAX_CACHE_ENTRIES);
                if removed > 0 {
                    eprintln!("[peaks] уборка кэша: удалено записей {removed}");
                }
            });
    }
    app.manage(PeaksState(shared));
}

/// D-18: очистить очереди (видимую и фоновую); идущие расчёты не трогаем.
pub fn reset(app: &tauri::AppHandle) {
    if let Some(st) = app.try_state::<PeaksState>() {
        lock(&st.0.inner).queue.clear();
    }
}

fn worker(sh: Arc<Shared>, first: bool) {
    let visible_only = first && sh.dedicated_visible;
    // Единственный воркер (одно ядро) считает и видимые строки: приоритет обычный (NFR-02).
    set_thread_priority(visible_only || !sh.dedicated_visible);
    loop {
        let (id, prio) = {
            let mut g = lock(&sh.inner);
            loop {
                if let Some(job) = g.queue.pop(visible_only) {
                    break job;
                }
                g = sh.cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        let res = catch_unwind(AssertUnwindSafe(|| process(&id, sh.cache_dir.as_deref())))
            .unwrap_or(Err((PeaksErrorReason::Decode, None)));
        let notify = {
            let mut g = lock(&sh.inner);
            let notify = g.queue.finish(&id);
            if let Err((reason, Some(key))) = &res {
                if should_remember(*reason) {
                    g.errors.put(id.clone(), (*key, *reason));
                }
            }
            notify
        };
        match res {
            Ok((peaks, key, outcome)) => {
                // Фоновое попадание в диск без запроса видимых — тихо и мимо LRU.
                let quiet = matches!(outcome, Outcome::Hit) && !notify;
                if !quiet {
                    lock(&sh.inner).lru.put(id.clone(), (key, peaks.clone()));
                    if let Err(e) = peaks.emit(&sh.app) {
                        eprintln!("[peaks] не удалось отправить peaks:ready: {e}");
                    }
                }
            }
            // Ошибки фоновых задач событий не дают (§8.2); ждут Visible-запроса.
            Err((reason, _)) => {
                if prio == PeaksPriority::Visible || notify {
                    let ev = PeaksErrorEvent { id, reason };
                    if let Err(e) = ev.emit(&sh.app) {
                        eprintln!("[peaks] не удалось отправить peaks:error: {e}");
                    }
                }
            }
        }
    }
}

/// Io — временный сбой; Cloud — после скачивания size и mtime те же, запомненный ключ блокировал
/// бы расчёт навсегда (а проверка облака дешёвая).
fn should_remember(reason: PeaksErrorReason) -> bool {
    !matches!(reason, PeaksErrorReason::Io | PeaksErrorReason::Cloud)
}

fn io_reason(e: &std::io::Error) -> PeaksErrorReason {
    if e.kind() == std::io::ErrorKind::NotFound {
        PeaksErrorReason::NotFound
    } else {
        PeaksErrorReason::Io
    }
}

/// Диск → расчёт. Результат расчёта с ошибкой в кэш не попадает.
fn process(id: &str, cache_dir: Option<&Path>) -> Result<(Peaks, u64, Outcome), Failure> {
    process_with(id, cache_dir, &compute::open_file, &is_cloud_only)
}

fn process_with(
    id: &str,
    cache_dir: Option<&Path>,
    open: &compute::Opener,
    is_cloud: &dyn Fn(&std::fs::Metadata) -> bool,
) -> Result<(Peaks, u64, Outcome), Failure> {
    let path = Path::new(id);
    let meta = std::fs::metadata(path).map_err(|e| (io_reason(&e), None))?;
    let key = cache::key_from_meta(id, &meta);
    let fail = |r| (r, Some(key));
    if let Some(dir) = cache_dir {
        if let Some((peaks, duration)) = cache::read(dir, key, id) {
            return Ok((
                Peaks {
                    id: id.to_string(),
                    peaks,
                    duration,
                },
                key,
                Outcome::Hit,
            ));
        }
    }
    // LIB-04: облачный файл без локальной копии не открываем (иначе запустим скачивание).
    if is_cloud(&meta) {
        return Err(fail(PeaksErrorReason::Cloud));
    }
    let (peaks, duration) = compute::compute_with(path, open).map_err(fail)?;
    debug_assert_eq!(peaks.len(), PEAK_COLUMNS * 2);
    if let Some(dir) = cache_dir {
        if let Err(e) = cache::write(dir, key, id, duration, &peaks) {
            eprintln!("[peaks] не удалось записать кэш: {e}");
        }
    }
    Ok((
        Peaks {
            id: id.to_string(),
            peaks,
            duration,
        },
        key,
        Outcome::Computed,
    ))
}

/// Облачный файл без локальной копии (LIB-04). Дубль `library::meta::is_cloud_only`: модуль `meta`
/// приватен для `library`, а менять `library/mod.rs` в рамках задачи нельзя. Значения флагов те же.
fn is_cloud_only(meta: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        meta.st_flags() & 0x4000_0000 != 0 // SF_DATALESS
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | OFFLINE
        meta.file_attributes() & (0x0040_0000 | 0x0004_0000 | 0x0000_1000) != 0
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

fn state(app: &tauri::AppHandle) -> Result<PeaksState, AppError> {
    app.try_state::<PeaksState>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| AppError::new(AppErrorCode::Internal, "пики не инициализированы"))
}

/// Что уже известно об id без расчёта.
enum Known {
    Peaks(Peaks),
    Error(PeaksErrorReason),
    Nothing,
}

/// Пики из LRU или запомненная ошибка, если запись актуальна (ключ файла не изменился).
fn known(sh: &Shared, id: &str) -> Known {
    let Some(meta) = std::fs::metadata(id).ok() else {
        return Known::Nothing;
    };
    let key = cache::key_from_meta(id, &meta);
    let mut g = lock(&sh.inner);
    match g.lru.get(id) {
        Some((k, p)) if k == key => return Known::Peaks(p),
        Some(_) => g.lru.remove(id),
        None => {}
    }
    match g.errors.get(id) {
        Some((k, r)) if k == key => Known::Error(r),
        Some(_) => {
            g.errors.remove(id);
            Known::Nothing
        }
        None => Known::Nothing,
    }
}

fn join_err(e: tauri::Error) -> AppError {
    AppError::new(AppErrorCode::Internal, e.to_string())
}

#[tauri::command]
pub async fn request_peaks(
    app: tauri::AppHandle,
    ids: Vec<TrackId>,
    priority: PeaksPriority,
) -> Result<(), AppError> {
    let st = state(&app)?;
    if priority == PeaksPriority::Visible && !ids.is_empty() {
        crate::perf::first_visible_peaks();
    }
    tauri::async_runtime::spawn_blocking(move || {
        let sh = &st.0;
        let mut missing = Vec::with_capacity(ids.len());
        for id in ids {
            match known(sh, &id) {
                Known::Peaks(p) => {
                    if priority == PeaksPriority::Visible {
                        if let Err(e) = p.emit(&sh.app) {
                            eprintln!("[peaks] не удалось отправить peaks:ready: {e}");
                        }
                    }
                }
                Known::Error(reason) => {
                    if priority == PeaksPriority::Visible {
                        let ev = PeaksErrorEvent { id, reason };
                        if let Err(e) = ev.emit(&sh.app) {
                            eprintln!("[peaks] не удалось отправить peaks:error: {e}");
                        }
                    }
                }
                Known::Nothing => missing.push(id),
            }
        }
        {
            let mut g = lock(&sh.inner);
            match priority {
                PeaksPriority::Visible => g.queue.push_visible(&missing),
                PeaksPriority::Background => g.queue.set_background(&missing),
            }
        }
        sh.cv.notify_all();
    })
    .await
    .map_err(join_err)
}

#[tauri::command]
pub async fn get_peaks(app: tauri::AppHandle, id: TrackId) -> Result<Option<Peaks>, AppError> {
    let st = state(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let sh = &st.0;
        if let Known::Peaks(p) = known(sh, &id) {
            return Some(p);
        }
        let dir = sh.cache_dir.as_deref()?;
        let meta = std::fs::metadata(&id).ok()?;
        let key = cache::key_from_meta(&id, &meta);
        let (peaks, duration) = cache::read(dir, key, &id)?;
        let p = Peaks {
            id: id.clone(),
            peaks,
            duration,
        };
        lock(&sh.inner).lru.put(id, (key, p.clone()));
        Some(p)
    })
    .await
    .map_err(join_err)
}

#[tauri::command]
pub async fn clear_peaks_cache(app: tauri::AppHandle) -> Result<(), AppError> {
    let st = state(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let sh = &st.0;
        {
            let mut g = lock(&sh.inner);
            g.lru.clear();
            g.errors.clear();
        }
        if let Some(dir) = sh.cache_dir.as_deref() {
            cache::clear_dir(dir);
        }
    })
    .await
    .map_err(join_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/library")
    }

    /// (относительный путь, ffprobe-длительность)
    const FILES: &[(&str, f64)] = &[
        ("Tagged.mp3", 2.142),
        ("Track 2.mp3", 1.1495),
        ("Track 10.mp3", 1.1495),
        ("Peak Time/Track 10.ogg", 1.0),
        ("Peak Time/Raw.aac", 1.1145),
        ("Peak Time/Track 2.aiff", 1.0),
        ("Peak Time/Lossless.m4a", 1.0),
        ("Разогрев/01 Intro.wav", 1.0),
        ("Разогрев/02 Медленный.flac", 1.0),
        // AAC без gapless-меток: декодер отдаёт и задержку кодера (~0.11 с); плеер играет столько же.
        ("Разогрев/Вложенная папка/Deep.m4a", 1.1146),
    ];

    #[test]
    fn peaks_for_all_fixture_formats() {
        for (rel, dur) in FILES {
            let (peaks, duration) =
                compute::compute(&fixtures().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
            assert_eq!(peaks.len(), PEAK_COLUMNS * 2, "{rel}");
            assert!((duration - dur).abs() < 0.1, "{rel}: {duration} vs {dur}");
            let max = peaks.iter().copied().max().unwrap_or(0);
            let min = peaks.iter().copied().min().unwrap_or(0);
            assert!(max > 10 && min < -10, "{rel}: амплитуда {min}..{max}");
            assert!(peaks.chunks(2).all(|c| c[0] <= c[1]), "{rel}: min <= max");
        }
    }

    #[test]
    fn broken_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.mp3");
        std::fs::write(&bad, vec![0x5Au8; 4096]).unwrap();
        assert_eq!(compute::compute(&bad), Err(PeaksErrorReason::Decode));
        let empty = dir.path().join("empty.mp3");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(compute::compute(&empty), Err(PeaksErrorReason::Decode));
        let missing = dir.path().join("none.mp3");
        assert_eq!(compute::compute(&missing), Err(PeaksErrorReason::NotFound));
        assert_eq!(
            process(missing.to_str().unwrap(), None).err().map(|f| f.0),
            Some(PeaksErrorReason::NotFound)
        );
    }

    #[test]
    fn process_uses_cache_and_invalidates_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let cache_dir = dir.path().join("cache").join("peaks");
        let track = dir.path().join("t.wav");
        std::fs::copy(fixtures().join("Разогрев/01 Intro.wav"), &track).unwrap();
        let id = track.to_str().unwrap();

        let (p1, k1, o1) = process(id, Some(&cache_dir)).unwrap();
        assert!(matches!(o1, Outcome::Computed));
        assert_eq!(std::fs::read_dir(&cache_dir).unwrap().count(), 1);
        let (p2, k2, o2) = process(id, Some(&cache_dir)).unwrap();
        assert!(matches!(o2, Outcome::Hit));
        assert_eq!((&p1, k1), (&p2, k2));

        // Файл изменился (другой размер) — ключ другой, промах.
        let mut data = std::fs::read(&track).unwrap();
        data.extend_from_slice(&[0; 64]);
        std::fs::write(&track, data).unwrap();
        let (_, k3, o3) = process(id, Some(&cache_dir)).unwrap();
        assert_ne!(k1, k3);
        assert!(matches!(o3, Outcome::Computed));
    }

    #[test]
    fn five_minute_file_timing() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            println!("ffmpeg не найден, тест пропущен");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        for (name, args) in [
            ("long.wav", vec!["-c:a", "pcm_s16le"]),
            ("long.mp3", vec!["-c:a", "libmp3lame", "-b:a", "192k"]),
            ("long.flac", vec!["-c:a", "flac"]),
        ] {
            let out = dir.path().join(name);
            let ok = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("sine=frequency=440:duration=300:sample_rate=44100")
                .args(["-ac", "2"])
                .args(&args)
                .arg(&out)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                println!("{name}: ffmpeg не смог создать файл, пропуск");
                continue;
            }
            let t = std::time::Instant::now();
            let (peaks, duration) = compute::compute(&out).unwrap();
            println!("пики 5-минутного {name}: {:?}", t.elapsed());
            assert!((duration - 300.0).abs() < 0.2, "{name}: {duration}");
            assert_eq!(peaks.len(), 2000);
            assert!(peaks.iter().copied().max().unwrap_or(0) > 10);
        }
    }

    /// Источник, который после `limit` прочитанных байт отдаёт ошибку ввода-вывода.
    struct FailAfter {
        inner: std::fs::File,
        left: u64,
    }
    impl std::io::Read for FailAfter {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.left == 0 {
                return Err(std::io::Error::other("обрыв чтения"));
            }
            let n = buf.len().min(self.left as usize);
            let got = self.inner.read(&mut buf[..n])?;
            self.left -= got as u64;
            Ok(got)
        }
    }
    impl std::io::Seek for FailAfter {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }
    impl symphonia::core::io::MediaSource for FailAfter {
        fn is_seekable(&self) -> bool {
            true
        }
        fn byte_len(&self) -> Option<u64> {
            self.inner.metadata().ok().map(|m| m.len())
        }
    }

    #[test]
    fn read_failure_is_io_and_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        let cache_dir = dir.path().join("peaks");
        let track = dir.path().join("t.wav");
        // 3 секунды PCM, чтобы обрыв пришёлся на середину.
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("sine=frequency=440:duration=3:sample_rate=44100")
            .arg(&track)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            println!("ffmpeg недоступен, тест пропущен");
            return;
        }
        let size = std::fs::metadata(&track).unwrap().len();
        let opener = move |p: &Path| -> std::io::Result<Box<dyn symphonia::core::io::MediaSource>> {
            Ok(Box::new(FailAfter {
                inner: std::fs::File::open(p)?,
                left: size / 2,
            }))
        };
        let res = process_with(
            track.to_str().unwrap(),
            Some(&cache_dir),
            &opener,
            &is_cloud_only,
        );
        assert_eq!(res.err().map(|f| f.0), Some(PeaksErrorReason::Io));
        assert!(!cache_dir.exists() || std::fs::read_dir(&cache_dir).unwrap().count() == 0);
        // Без обрыва тот же файл считается и кэшируется.
        assert!(process(track.to_str().unwrap(), Some(&cache_dir)).is_ok());
        assert_eq!(std::fs::read_dir(&cache_dir).unwrap().count(), 1);
    }

    #[test]
    fn duration_matches_rodio_gapless() {
        use rodio::Source;
        for rel in [
            "Разогрев/Вложенная папка/Deep.m4a",
            "Peak Time/Lossless.m4a",
        ] {
            let path = fixtures().join(rel);
            let (_, duration) = compute::compute(&path).unwrap();
            let file = std::fs::File::open(&path).unwrap();
            let len = file.metadata().unwrap().len();
            let dec = rodio::decoder::DecoderBuilder::new()
                .with_data(file)
                .with_byte_len(len)
                .with_gapless(true)
                .build()
                .unwrap();
            let rodio_dur = dec.total_duration().map(|d| d.as_secs_f64());
            let (ch, sr) = (dec.channels().get() as f64, dec.sample_rate().get() as f64);
            let played = dec.count() as f64 / ch / sr;
            println!("{rel}: пики {duration}, rodio {rodio_dur:?}, rodio сыграно {played}");
            // `total_duration` rodio — оценка по заголовку (n_frames), у AAC без gapless-меток она
            // не совпадает с реально декодируемым; эталон — число сэмплов, которое плеер отдаёт.
            assert!(
                (duration - played).abs() < 0.01,
                "{rel}: {duration} vs {played}"
            );
            if let Some(r) = rodio_dur.filter(|_| rel.contains("Lossless")) {
                assert!((duration - r).abs() < 0.01, "{rel}: {duration} vs {r}");
            }
        }
    }

    #[test]
    fn cloud_file_is_computed_after_download() {
        assert!(!should_remember(PeaksErrorReason::Cloud));
        assert!(!should_remember(PeaksErrorReason::Io));
        assert!(should_remember(PeaksErrorReason::Decode));
        assert!(should_remember(PeaksErrorReason::NotFound));
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("t.wav");
        std::fs::copy(fixtures().join("Разогрев/01 Intro.wav"), &track).unwrap();
        let id = track.to_str().unwrap();
        let cache_dir = dir.path().join("peaks");
        let r = process_with(id, Some(&cache_dir), &compute::open_file, &|_| true);
        assert_eq!(r.err().map(|f| f.0), Some(PeaksErrorReason::Cloud));
        // «Скачали»: файл тот же (size и mtime не менялись), проверка облака теперь false.
        let r = process_with(id, Some(&cache_dir), &compute::open_file, &|_| false);
        assert!(r.is_ok());
    }

    #[test]
    fn vbr_mp3_without_xing_gets_peaks() {
        // n_frames у MP3 без Xing/VBRI — оценка (здесь сильно завышенная из-за тишины в начале);
        // пики должны считаться и кэшироваться.
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            println!("ffmpeg не найден, тест пропущен");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mp3 = dir.path().join("noxing.mp3");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo:d=10"])
            .args(["-f", "lavfi", "-i", "sine=f=440:r=44100:d=5"])
            .args(["-filter_complex", "[0][1]concat=n=2:v=0:a=1"])
            .args(["-c:a", "libmp3lame", "-q:a", "4", "-write_xing", "0"])
            .arg(&mp3)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            println!("ffmpeg не смог закодировать mp3, тест пропущен");
            return;
        }
        let cache_dir = dir.path().join("peaks");
        let r = process(mp3.to_str().unwrap(), Some(&cache_dir));
        let peaks = r.expect("пики для mp3 без Xing").0;
        assert!((peaks.duration - 15.0).abs() < 0.2, "{}", peaks.duration);
        assert_eq!(std::fs::read_dir(&cache_dir).unwrap().count(), 1);
    }

    #[test]
    fn truncated_file_is_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        let src = fixtures().join("Разогрев/02 Медленный.flac");
        let bytes = std::fs::read(&src).unwrap();
        let cut = dir.path().join("cut.flac");
        std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        let cache_dir = dir.path().join("peaks");
        let r = process(cut.to_str().unwrap(), Some(&cache_dir));
        println!("обрезанный flac: {:?}", r.as_ref().err().map(|f| f.0));
        assert!(r.is_err());
        assert!(!cache_dir.exists() || std::fs::read_dir(&cache_dir).unwrap().count() == 0);
    }
}
