//! Плеер и аудиоустройства (PLY-01…10, NFR-03, D-21, D-22). Команды — контракт в `super`.
//!
//! Архитектура: поток-движок владеет аудиопотоком (`!Send`) и текущим треком; команды Tauri
//! отправляют ему замыкания через канал и ждут ответ с таймаутом в `spawn_blocking`.
//! Файл открывается и декодер готовится в потоке команды, вне движка (D-22): движку уходят
//! «начало загрузки, запрос N» (сразу `loading = true`) и затем готовый декодер с тем же N;
//! устаревшие запросы отбрасываются ошибкой `Superseded` (UI её игнорирует).
//! `player:state` — ~10 раз/с во время воспроизведения и сразу при любом изменении;
//! при доигрывании сначала `player:state` (playing=false, position=duration), затем `player:ended`.
//! Паника внутри движка (задача или tick) не убивает поток: трек сбрасывается, уходит `player:state`.

mod backend;
mod logic;
mod source;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use self::backend::RodioBackend;
use self::logic::{engine_unavailable, Backend, Out, PlayerCore};
use super::{AudioDevice, DeviceLostEvent, PlayerEndedEvent};
use crate::model::{AppError, AppErrorCode, TrackId};

type Core = PlayerCore<RodioBackend>;
type Job = Box<dyn FnOnce(&mut Core) + Send>;

const TICK: Duration = Duration::from_millis(100);
const DEVICE_POLL: Duration = Duration::from_secs(2);
/// Потолок интервала опроса, пока устройств нет вовсе.
const DEVICE_POLL_MAX: Duration = Duration::from_secs(10);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT_MESSAGE: &str = "Аудиодвижок не отвечает";

/// Движок не ответил за `REPLY_TIMEOUT`.
struct TimedOut;

/// Управляющий дескриптор движка (состояние Tauri).
#[derive(Clone)]
pub struct PlayerHandle {
    tx: Sender<Job>,
}

impl PlayerHandle {
    /// Выполнить `f` в потоке движка и дождаться результата. Если ответ не пришёл за
    /// `REPLY_TIMEOUT`, задача помечается отменённой: когда движок до неё доберётся, она не выполнится.
    fn call<T, F>(&self, f: F) -> Result<T, AppError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Core) -> Result<T, AppError> + Send + 'static,
    {
        self.call_timed(f)
            .unwrap_or_else(|TimedOut| Err(AppError::new(AppErrorCode::Internal, TIMEOUT_MESSAGE)))
    }

    /// Как `call`, но таймаут ответа — отдельный результат, а не ошибка с текстом.
    fn call_timed<T, F>(&self, f: F) -> Result<Result<T, AppError>, TimedOut>
    where
        T: Send + 'static,
        F: FnOnce(&mut Core) -> Result<T, AppError> + Send + 'static,
    {
        let (rtx, rrx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let job: Job = Box::new(move |core| {
            if flag.load(Ordering::SeqCst) {
                return;
            }
            let _ = rtx.send(f(core));
        });
        if self.tx.send(job).is_err() {
            return Ok(Err(engine_unavailable()));
        }
        match rrx.recv_timeout(REPLY_TIMEOUT) {
            Ok(r) => Ok(r),
            Err(RecvTimeoutError::Timeout) => {
                cancelled.store(true, Ordering::SeqCst);
                Err(TimedOut)
            }
            // Задача была принята, но ответа нет: она запаниковала (движок перехватил панику).
            Err(RecvTimeoutError::Disconnected) => Ok(Err(AppError::new(
                AppErrorCode::Internal,
                "Ошибка воспроизведения",
            ))),
        }
    }

    /// PLY-02, PLY-10, D-22: открытие файла вне движка, с номером запроса.
    fn open_and_play(&self, id: TrackId, position: f64) -> Result<(), AppError> {
        let id_begin = id.clone();
        let req = self.call(move |c| Ok(c.begin_load(&id_begin, position)))?;
        let prepared = RodioBackend::prepare(&id, position);
        match self.call_timed(move |c| c.finish_load(req, &id, position, prepared)) {
            Ok(result) => result,
            Err(TimedOut) => {
                // Ответ не дождались: задача отменена, а `loading` иначе остался бы навсегда.
                let _ = self
                    .tx
                    .send(Box::new(move |c: &mut Core| c.cancel_load(req)));
                Err(AppError::new(AppErrorCode::Internal, TIMEOUT_MESSAGE))
            }
        }
    }

    fn toggle(&self) -> Result<(), AppError> {
        match self.call(|c| Ok(c.toggle()))? {
            Some((id, position)) => self.open_and_play(id, position),
            None => Ok(()),
        }
    }

    fn seek(&self, position: f64) -> Result<(), AppError> {
        match self.call(move |c| Ok(c.begin_seek(position)))? {
            Some((req, id, target)) => {
                let prepared = RodioBackend::prepare(&id, target);
                self.call(move |c| c.finish_seek(req, target, prepared))
            }
            None => Ok(()),
        }
    }
}

fn emit(app: &AppHandle, events: Vec<Out>) {
    for e in events {
        match e {
            Out::State(s) => {
                let _ = s.emit(app);
            }
            Out::Ended(track_id) => {
                let _ = PlayerEndedEvent { track_id }.emit(app);
            }
            Out::DeviceLost(name) => {
                let _ = DeviceLostEvent { name }.emit(app);
            }
        }
    }
}

/// Выполнить шаг движка; при панике сбросить трек (`player:state` уходит из `recover_from_panic`).
fn guarded<R>(core: &mut Core, f: impl FnOnce(&mut Core) -> R) -> Option<R> {
    match catch_unwind(AssertUnwindSafe(|| f(core))) {
        Ok(r) => Some(r),
        Err(_) => {
            core.recover_from_panic();
            None
        }
    }
}

fn engine_loop(app: AppHandle, rx: mpsc::Receiver<Job>) {
    let mut backend = RodioBackend::new();
    // Открываем выход заранее: первый play не платит за открытие потока (NFR-03).
    // Если играть никто не начнёт, выход закроется по простою (D-21).
    let _ = backend.open_device(None);
    let mut core = PlayerCore::new(backend);
    let mut next_tick = Instant::now() + TICK;
    let mut next_poll = Instant::now() + DEVICE_POLL;
    let mut poll_interval = DEVICE_POLL;
    let mut no_devices = false;
    loop {
        let wait = next_tick.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(job) => {
                guarded(&mut core, |c| job(c));
                emit(&app, core.take_events());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let now = Instant::now();
        if now >= next_tick {
            next_tick = now + TICK;
            guarded(&mut core, |c| c.tick(now));
            crate::perf::report_play_latency();
            // Ошибка потока ускоряет проверку, но не при отсутствии устройств (там backoff).
            if now >= next_poll || (!no_devices && core.needs_device_check()) {
                let found = guarded(&mut core, |c| c.check_devices()).unwrap_or(true);
                no_devices = !found;
                poll_interval = if found {
                    DEVICE_POLL
                } else {
                    (poll_interval * 2).min(DEVICE_POLL_MAX)
                };
                next_poll = now + poll_interval;
            }
            emit(&app, core.take_events());
        }
    }
}

/// Запуск движка. PLY-09: плеер создаётся пустым и остановленным.
pub fn init(app: &tauri::AppHandle) {
    let (tx, rx) = mpsc::channel::<Job>();
    let handle_app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("audio-engine".into())
        .spawn(move || engine_loop(handle_app, rx));
    if spawned.is_ok() {
        app.manage(PlayerHandle { tx });
    }
}

/// D-18: новая сессия UI (загрузка страницы) — стоп, трек забыт, устройство — системное;
/// уходит пустой `player:state`. Не ждёт движок.
pub fn reset(app: &tauri::AppHandle) {
    if let Some(h) = app.try_state::<PlayerHandle>() {
        let _ = h.tx.send(Box::new(|core: &mut Core| core.reset()));
    }
}

fn handle(app: &AppHandle) -> Result<PlayerHandle, AppError> {
    app.try_state::<PlayerHandle>()
        .map(|s| s.inner().clone())
        .ok_or_else(engine_unavailable)
}

async fn run<T, F>(app: &AppHandle, f: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce(PlayerHandle) -> Result<T, AppError> + Send + 'static,
{
    let h = handle(app)?;
    tauri::async_runtime::spawn_blocking(move || f(h))
        .await
        .map_err(|_| engine_unavailable())?
}

// Устаревший запрос (новый play/seek/stop пришёл раньше) возвращает код `superseded`: UI его игнорирует.
#[tauri::command]
pub async fn player_play(app: AppHandle, id: TrackId, position: f64) -> Result<(), AppError> {
    crate::perf::play_requested();
    run(&app, move |h| h.open_and_play(id, position)).await
}

#[tauri::command]
pub async fn player_toggle(app: AppHandle) -> Result<(), AppError> {
    run(&app, |h| h.toggle()).await
}

#[tauri::command]
pub async fn player_seek(app: AppHandle, position: f64) -> Result<(), AppError> {
    run(&app, move |h| h.seek(position)).await
}

#[tauri::command]
pub async fn player_stop(app: AppHandle) -> Result<(), AppError> {
    run(&app, |h| {
        h.call(|c| {
            c.stop();
            Ok(())
        })
    })
    .await
}

// Громкость 0…1 (значение вне диапазона зажимается). Регулятор линейный по `v`, а к сэмплам
// применяется кривая v·v: так ход регулятора ближе к восприятию громкости, а малые значения тише.
#[tauri::command]
pub async fn player_set_volume(app: AppHandle, volume: f64) -> Result<(), AppError> {
    run(&app, move |h| {
        h.call(move |c| {
            c.set_volume(volume);
            Ok(())
        })
    })
    .await
}

#[tauri::command]
pub async fn list_audio_devices(app: AppHandle) -> Result<Vec<AudioDevice>, AppError> {
    run(&app, |h| h.call(|c| c.list_devices())).await
}

#[tauri::command]
pub async fn set_audio_device(app: AppHandle, name: Option<String>) -> Result<(), AppError> {
    run(&app, move |h| h.call(move |c| c.set_device(name))).await
}

#[cfg(test)]
mod tests {
    use super::backend::{open_decoder, RodioBackend};
    use super::logic::{Backend, PlayerCore};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    fn fixtures() -> Vec<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/library");
        walkdir::WalkDir::new(root)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                !name.starts_with('.')
                    && !name.starts_with("._")
                    && matches!(
                        p.extension().and_then(|e| e.to_str()),
                        Some("mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "aiff")
                    )
            })
            .collect()
    }

    #[test]
    fn all_fixtures_decode_and_seek_without_output() {
        let files = fixtures();
        assert!(files.len() >= 9, "найдено {} фикстур", files.len());
        for p in files {
            let path = p.to_str().unwrap();
            let (mut dec, dur) =
                open_decoder(path, 0.0).unwrap_or_else(|e| panic!("{path}: {}", e.message));
            assert!(dec.next().is_some(), "{path}: нет сэмплов");
            let mid = dur.map(|d| d / 2.0).unwrap_or(0.5);
            let (mut dec2, _) =
                open_decoder(path, mid).unwrap_or_else(|e| panic!("{path} seek: {}", e.message));
            assert!(
                dec2.next().is_some() || dur.is_some(),
                "{path}: после seek нет сэмплов"
            );
            eprintln!("{path}: duration={dur:?}");
        }
    }

    #[test]
    fn deep_m4a_decoded_frames_define_end_position() {
        // D-20: после окончания позиция = фактически декодированные кадры (≈ 1.1146 с у AAC с
        // задержкой), а не длительность из контейнера.
        use super::source::ControlledSource;
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/library/Разогрев/Вложенная папка/Deep.m4a");
        let (dec, container) = open_decoder(p.to_str().unwrap(), 0.0).unwrap();
        let (mut src, ctl) = ControlledSource::new(dec, false, 1.0);
        while src.next().is_some() {}
        assert!(ctl.is_finished() && !ctl.has_failed());
        let pos = ctl.elapsed();
        eprintln!("Deep.m4a: контейнер {container:?}, кадры {pos}");
        assert!((pos - 1.1146).abs() < 0.002, "позиция {pos}");
        assert!(pos >= container.unwrap_or(0.0));
    }

    #[test]
    fn missing_file_is_not_found() {
        let e = open_decoder("/no/such/file.mp3", 0.0).err().unwrap();
        assert_eq!(e.code, crate::model::AppErrorCode::NotFound);
        assert_eq!(e.message, "Файл не найден");
    }

    #[test]
    fn garbage_file_is_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bad.mp3");
        std::fs::write(&p, b"definitely not audio").unwrap();
        let e = open_decoder(p.to_str().unwrap(), 0.0).err().unwrap();
        assert_eq!(e.code, crate::model::AppErrorCode::Io);
    }

    fn wait_audio(core: &PlayerCore<RodioBackend>, t0: Instant) -> Option<Duration> {
        while t0.elapsed() < Duration::from_secs(2) {
            if core.state().position > 0.0 {
                return Some(t0.elapsed());
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        None
    }

    #[cfg(target_os = "macos")]
    fn coreaudiod_assertions() -> String {
        let out = std::process::Command::new("pmset")
            .args(["-g", "assertions"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        out.lines()
            .filter(|l| l.contains("coreaudiod"))
            .collect::<Vec<_>>()
            .join(" | ")
    }
    #[cfg(not(target_os = "macos"))]
    fn coreaudiod_assertions() -> String {
        String::new()
    }

    /// Ручной прогон с реальным выводом (громкость 0.2, звук < 2 с):
    /// `cargo test real_output -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_output_latency_and_controls() {
        let wav =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/library/Разогрев/01 Intro.wav");
        let id = wav.to_str().unwrap().to_string();
        let mut core = PlayerCore::new(RodioBackend::new());
        core.set_volume(0.2);
        // Прогрев потока, как при старте приложения.
        let _ = Backend::open_device(core.backend_mut(), None);
        let t0 = Instant::now();
        core.play(&id, 0.0).expect("play");
        let t_cmd = t0.elapsed();
        eprintln!(
            "NFR-03 (выход открыт): команда {t_cmd:?}, первый проигранный буфер {:?}",
            wait_audio(&core, t0)
        );
        std::thread::sleep(Duration::from_millis(200));
        eprintln!("pmset (играет): {}", coreaudiod_assertions());
        assert!(core.toggle().is_none());
        // Пауза: затухание 8 мс, дальше позиция стоит.
        std::thread::sleep(Duration::from_millis(60));
        let p1 = core.state().position;
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(core.state().position, p1, "на паузе позиция стоит");
        core.seek(0.5).unwrap();
        assert!((core.state().position - 0.5).abs() < 0.05);
        assert!(!core.state().loading && !core.state().playing);
        assert!(core.toggle().is_none());
        std::thread::sleep(Duration::from_millis(300));
        assert!(core.state().position > 0.6);

        // D-21: простой 30 с (время подменяем), выход закрывается, затем первый звук после простоя.
        core.toggle();
        let now = Instant::now();
        core.tick(now);
        core.tick(now + Duration::from_secs(31));
        assert!(!Backend::is_open(core.backend_mut()), "выход закрыт");
        std::thread::sleep(Duration::from_millis(1500));
        eprintln!("pmset (выход закрыт): {}", coreaudiod_assertions());
        let t1 = Instant::now();
        core.play(&id, 0.0).expect("play после простоя");
        eprintln!(
            "NFR-03 (после простоя): команда {:?}, первый проигранный буфер {:?}",
            t1.elapsed(),
            wait_audio(&core, t1)
        );
        std::thread::sleep(Duration::from_millis(300));
        core.stop();
    }
}
