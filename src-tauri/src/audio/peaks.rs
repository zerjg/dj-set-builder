//! Пики: очередь расчёта, декодирование, кэш (§9.2, NFR-02, TRK-02, TRK-05). Команды — контракт в `super`.
//!
//! Устройство:
//! - `request_peaks(Visible)`: id, уже лежащие в LRU, отдаются сразу событием `peaks:ready`; остальные
//!   ставятся в начало очереди. Дисковый кэш проверяет воркер (в фоне, не в главном потоке).
//! - `request_peaks(Background)`: заменяет фоновую очередь. Попадания в LRU пропускаются. Попадание
//!   в дисковый кэш в фоновой задаче НЕ порождает событие (UI запросит видимые сам, а десятки
//!   тысяч событий перегрузили бы IPC); событие приходит только когда пики реально посчитаны
//!   (появилась точная длительность) либо когда за время расчёта id запросили как видимый.
//! - воркеры: `max(1, ядра - 1)` потоков, общая очередь + `Condvar`; видимые раньше фоновых;
//!   один id не считается дважды одновременно.

mod cache;
mod compute;
mod queue;

use crate::library::meta::is_cloud_only;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use tauri::Manager;
use tauri_specta::Event;

use super::{Peaks, PeaksErrorEvent, PeaksErrorReason, PeaksPriority, PEAK_COLUMNS};
use crate::model::{AppError, AppErrorCode, TrackId};

use cache::Lru;
use queue::Queue;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Inner {
    queue: Queue,
    /// Ключ файла (путь + размер + mtime) вместе с пиками: устаревшая запись — промах.
    lru: Lru<(u64, Peaks)>,
}

struct Shared {
    app: tauri::AppHandle,
    cache_dir: Option<PathBuf>,
    inner: Mutex<Inner>,
    cv: Condvar,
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

fn pool_size() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    cores.saturating_sub(1).max(1)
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
    let shared = Arc::new(Shared {
        app: app.clone(),
        cache_dir,
        inner: Mutex::new(Inner {
            queue: Queue::default(),
            lru: Lru::new(cache::LRU_CAPACITY),
        }),
        cv: Condvar::new(),
    });
    for i in 0..pool_size() {
        let sh = shared.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("peaks-{i}"))
            .spawn(move || worker(sh));
        if let Err(e) = spawned {
            eprintln!("[peaks] не удалось запустить воркер: {e}");
        }
    }
    app.manage(PeaksState(shared));
}

fn worker(sh: Arc<Shared>) {
    loop {
        let (id, prio) = {
            let mut g = lock(&sh.inner);
            loop {
                if let Some(job) = g.queue.pop() {
                    break job;
                }
                g = sh.cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        let silent_ok = prio == PeaksPriority::Background;
        let res = catch_unwind(AssertUnwindSafe(|| {
            process(&id, sh.cache_dir.as_deref(), silent_ok)
        }))
        .unwrap_or(Err(PeaksErrorReason::Decode));
        let notify = lock(&sh.inner).queue.finish(&id);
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
            Err(reason) => {
                let ev = PeaksErrorEvent { id, reason };
                if let Err(e) = ev.emit(&sh.app) {
                    eprintln!("[peaks] не удалось отправить peaks:error: {e}");
                }
            }
        }
    }
}

fn io_reason(e: &std::io::Error) -> PeaksErrorReason {
    if e.kind() == std::io::ErrorKind::NotFound {
        PeaksErrorReason::NotFound
    } else {
        PeaksErrorReason::Io
    }
}

/// Диск → расчёт. `_silent_ok` зарезервирован для будущей оптимизации (не читать пики целиком).
fn process(
    id: &str,
    cache_dir: Option<&Path>,
    _silent_ok: bool,
) -> Result<(Peaks, u64, Outcome), PeaksErrorReason> {
    let path = Path::new(id);
    let meta = std::fs::metadata(path).map_err(|e| io_reason(&e))?;
    let key = cache::key_from_meta(id, &meta);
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
    if is_cloud_only(&meta) {
        return Err(PeaksErrorReason::Cloud);
    }
    let (peaks, duration) = compute::compute(path)?;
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

fn state(app: &tauri::AppHandle) -> Result<PeaksState, AppError> {
    app.try_state::<PeaksState>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| AppError::new(AppErrorCode::Internal, "пики не инициализированы"))
}

/// Пики из LRU, если запись актуальна (ключ файла не изменился).
fn memory_hit(sh: &Shared, id: &str) -> Option<Peaks> {
    let meta = std::fs::metadata(id).ok()?;
    let key = cache::key_from_meta(id, &meta);
    let mut g = lock(&sh.inner);
    match g.lru.get(id) {
        Some((k, p)) if k == key => Some(p),
        Some(_) => {
            g.lru.remove(id);
            None
        }
        None => None,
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
    tauri::async_runtime::spawn_blocking(move || {
        let sh = &st.0;
        let mut missing = Vec::with_capacity(ids.len());
        for id in ids {
            match memory_hit(sh, &id) {
                Some(p) => {
                    if priority == PeaksPriority::Visible {
                        if let Err(e) = p.emit(&sh.app) {
                            eprintln!("[peaks] не удалось отправить peaks:ready: {e}");
                        }
                    }
                }
                None => missing.push(id),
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
        if let Some(p) = memory_hit(sh, &id) {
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
        lock(&sh.inner).lru.clear();
        if let Some(dir) = sh.cache_dir.as_deref() {
            match std::fs::remove_dir_all(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(AppError::new(
                        AppErrorCode::Io,
                        format!("не удалось очистить кэш пиков: {e}"),
                    ))
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(join_err)?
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
        // AAC: symphonia не срезает задержку кодера (~0.11 с), ffprobe показывает 1.0.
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
            process(missing.to_str().unwrap(), None, false).err(),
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

        let (p1, k1, o1) = process(id, Some(&cache_dir), false).unwrap();
        assert!(matches!(o1, Outcome::Computed));
        assert_eq!(std::fs::read_dir(&cache_dir).unwrap().count(), 1);
        let (p2, k2, o2) = process(id, Some(&cache_dir), false).unwrap();
        assert!(matches!(o2, Outcome::Hit));
        assert_eq!((&p1, k1), (&p2, k2));

        // Файл изменился (другой размер) — ключ другой, промах.
        let mut data = std::fs::read(&track).unwrap();
        data.extend_from_slice(&[0; 64]);
        std::fs::write(&track, data).unwrap();
        let (_, k3, o3) = process(id, Some(&cache_dir), false).unwrap();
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
}
