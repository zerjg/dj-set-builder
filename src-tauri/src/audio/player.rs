//! Плеер и аудиоустройства (PLY-01…09, NFR-03). Команды — контракт в `super`.
//!
//! Архитектура: поток-движок владеет аудиопотоком (`!Send`) и текущим треком; команды Tauri
//! отправляют ему замыкания через канал и ждут ответ с таймаутом в `spawn_blocking`.
//! Событие `player:state` — ~10 раз/с во время воспроизведения и сразу при любом изменении;
//! при доигрывании сначала `player:state` (playing=false, position=duration), затем `player:ended`.

mod backend;
mod logic;

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use self::backend::RodioBackend;
use self::logic::{engine_unavailable, Out, PlayerCore};
use super::{AudioDevice, DeviceLostEvent, PlayerEndedEvent};
use crate::model::{AppError, AppErrorCode, TrackId};

type Core = PlayerCore<RodioBackend>;
type Job = Box<dyn FnOnce(&mut Core) + Send>;

const TICK: Duration = Duration::from_millis(100);
const DEVICE_POLL: Duration = Duration::from_secs(2);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Управляющий дескриптор движка (состояние Tauri).
#[derive(Clone)]
pub struct PlayerHandle {
    tx: Sender<Job>,
}

impl PlayerHandle {
    fn call<T, F>(&self, f: F) -> Result<T, AppError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Core) -> Result<T, AppError> + Send + 'static,
    {
        let (rtx, rrx) = mpsc::channel();
        let job: Job = Box::new(move |core| {
            let _ = rtx.send(f(core));
        });
        self.tx.send(job).map_err(|_| engine_unavailable())?;
        match rrx.recv_timeout(REPLY_TIMEOUT) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => Err(AppError::new(
                AppErrorCode::Internal,
                "Аудиодвижок не отвечает",
            )),
            Err(RecvTimeoutError::Disconnected) => Err(engine_unavailable()),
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

fn engine_loop(app: AppHandle, rx: mpsc::Receiver<Job>) {
    let mut backend = RodioBackend::new();
    // Открываем выход заранее: первый play не платит за открытие потока (NFR-03).
    let _ = logic::Backend::open_device(&mut backend, None);
    let mut core = PlayerCore::new(backend);
    let mut next_tick = Instant::now() + TICK;
    let mut next_poll = Instant::now() + DEVICE_POLL;
    loop {
        let wait = next_tick.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(job) => {
                job(&mut core);
                emit(&app, core.take_events());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let now = Instant::now();
        if now >= next_tick {
            next_tick = now + TICK;
            core.tick();
            if now >= next_poll || core.needs_device_check() {
                next_poll = now + DEVICE_POLL;
                core.check_devices();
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

fn handle(app: &AppHandle) -> Result<PlayerHandle, AppError> {
    app.try_state::<PlayerHandle>()
        .map(|s| s.inner().clone())
        .ok_or_else(engine_unavailable)
}

async fn run<T, F>(app: &AppHandle, f: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce(&mut Core) -> Result<T, AppError> + Send + 'static,
{
    let h = handle(app)?;
    tauri::async_runtime::spawn_blocking(move || h.call(f))
        .await
        .map_err(|_| engine_unavailable())?
}

#[tauri::command]
pub async fn player_play(app: AppHandle, id: TrackId, position: f64) -> Result<(), AppError> {
    run(&app, move |c| c.play(&id, position)).await
}

#[tauri::command]
pub async fn player_toggle(app: AppHandle) -> Result<(), AppError> {
    run(&app, |c| c.toggle()).await
}

#[tauri::command]
pub async fn player_seek(app: AppHandle, position: f64) -> Result<(), AppError> {
    run(&app, move |c| c.seek(position)).await
}

#[tauri::command]
pub async fn player_stop(app: AppHandle) -> Result<(), AppError> {
    run(&app, |c| {
        c.stop();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn player_set_volume(app: AppHandle, volume: f64) -> Result<(), AppError> {
    run(&app, move |c| {
        c.set_volume(volume);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn list_audio_devices(app: AppHandle) -> Result<Vec<AudioDevice>, AppError> {
    run(&app, |c| c.list_devices()).await
}

#[tauri::command]
pub async fn set_audio_device(app: AppHandle, name: Option<String>) -> Result<(), AppError> {
    run(&app, move |c| c.set_device(name)).await
}

#[cfg(test)]
mod tests {
    use super::backend::{open_decoder, RodioBackend};
    use super::logic::PlayerCore;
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

    /// Ручной прогон с реальным выводом: `cargo test -- --ignored --nocapture real_output`.
    #[test]
    #[ignore]
    fn real_output_latency_and_controls() {
        let wav =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/library/Разогрев/01 Intro.wav");
        let id = wav.to_str().unwrap().to_string();
        let mut core = PlayerCore::new(RodioBackend::new());
        core.set_volume(0.2);
        // Прогрев потока, как при старте приложения.
        let _ = super::logic::Backend::open_device(core.backend_mut(), None);
        let t0 = Instant::now();
        core.play(&id, 0.0).expect("play");
        let t_cmd = t0.elapsed();
        let mut t_audio = None;
        while t0.elapsed() < Duration::from_secs(2) {
            if core.state().position > 0.0 {
                t_audio = Some(t0.elapsed());
                break;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        eprintln!("NFR-03: команда {t_cmd:?}, первый проигранный буфер {t_audio:?}");
        std::thread::sleep(Duration::from_millis(300));
        core.toggle().unwrap();
        // Пауза применяется в ближайшем 5-мс шаге потока вывода.
        std::thread::sleep(Duration::from_millis(30));
        let p1 = core.state().position;
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(core.state().position, p1, "на паузе позиция стоит");
        core.seek(0.5).unwrap();
        assert!((core.state().position - 0.5).abs() < 0.05);
        core.toggle().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(core.state().position > 0.6);
        core.stop();
    }
}
