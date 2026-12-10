//! Бэкенд вывода на rodio 0.23 (декодер symphonia внутри rodio) и cpal 0.18.
//! Бэкенд создаётся и живёт в потоке движка: поток cpal может быть `!Send`.
//! Файл открывается и декодер готовится в `prepare` — вне потока движка (D-22).

use std::fs::File;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait};
use rodio::decoder::{Decoder, DecoderBuilder};
use rodio::stream::{DeviceSinkBuilder, MixerDeviceSink};
use rodio::Source;

use super::logic::{Backend, Loaded, Voice};
use super::source::{Control, ControlledSource};
use crate::audio::AudioDevice;
use crate::model::{AppError, AppErrorCode};

struct ActiveSink {
    sink: MixerDeviceSink,
    device_name: String,
}

pub struct RodioBackend {
    sink: Option<ActiveSink>,
    /// Желаемое устройство для ленивого открытия; `None` — системное.
    desired: Option<String>,
    stream_error: Arc<AtomicBool>,
}

/// Готовый к запуску декодер (файл открыт, seek выполнен).
pub struct Prepared {
    decoder: Decoder<File>,
    duration: Option<f64>,
}

pub struct RodioVoice {
    ctl: Arc<Control>,
    /// Позиция, с которой начат источник (seek выполнен до запуска).
    base: f64,
}

impl Voice for RodioVoice {
    fn position(&self) -> f64 {
        self.base + self.ctl.elapsed()
    }
    fn is_finished(&self) -> bool {
        self.ctl.is_finished()
    }
    fn has_failed(&self) -> bool {
        self.ctl.has_failed()
    }
    fn set_paused(&mut self, paused: bool) {
        self.ctl.set_paused(paused);
    }
    fn set_volume(&mut self, volume: f32) {
        self.ctl.set_volume(volume);
    }
}

impl Drop for RodioVoice {
    /// Короткое затухание вместо обрыва (без щелчка); источник сам уходит из микшера.
    fn drop(&mut self) {
        self.ctl.stop();
    }
}

fn no_device() -> AppError {
    AppError::new(AppErrorCode::Io, "Нет доступного аудиоустройства вывода")
}

fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_string())
}

impl Default for RodioBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RodioBackend {
    pub fn new() -> Self {
        Self {
            sink: None,
            desired: None,
            stream_error: Arc::new(AtomicBool::new(false)),
        }
    }

    fn ensure_sink(&mut self) -> Result<(), AppError> {
        if self.sink.is_some() {
            return Ok(());
        }
        let desired = self.desired.clone();
        match self.open_device(desired.as_deref()) {
            Ok(()) => Ok(()),
            Err(_) if desired.is_some() => self.open_device(None),
            Err(e) => Err(e),
        }
    }

    fn open_error(e: impl std::fmt::Display) -> AppError {
        AppError::new(
            AppErrorCode::Io,
            format!("Не удалось открыть аудиовыход: {e}"),
        )
    }
}

fn decode_error(e: impl std::fmt::Display) -> AppError {
    AppError::new(
        AppErrorCode::Io,
        format!("Не удаётся воспроизвести файл: формат не поддерживается или файл повреждён ({e})"),
    )
}

fn open_file(path: &str) -> Result<(File, u64), AppError> {
    let file = File::open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => AppError::new(AppErrorCode::NotFound, "Файл не найден"),
        ErrorKind::PermissionDenied => {
            AppError::new(AppErrorCode::PermissionDenied, "Нет доступа к файлу")
        }
        _ => AppError::new(AppErrorCode::Io, format!("Не удалось открыть файл: {e}")),
    })?;
    let len = file
        .metadata()
        .map_err(|e| AppError::new(AppErrorCode::Io, format!("Не удалось открыть файл: {e}")))?
        .len();
    Ok((file, len))
}

fn build_decoder(path: &str, coarse: bool) -> Result<Decoder<File>, AppError> {
    // Каждая попытка открывает файл заново: никакого общего смещения у клонов дескриптора.
    let (file, len) = open_file(path)?;
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let mut b = DecoderBuilder::new()
        .with_data(file)
        .with_byte_len(len)
        .with_gapless(true)
        .with_coarse_seek(coarse);
    if let Some(ext) = &ext {
        b = b.with_hint(ext);
    }
    b.build().map_err(decode_error)
}

/// Открыть файл и подготовить декодер, уже стоящий на `start`. Не требует выхода и потока движка.
pub fn open_decoder(path: &str, start: f64) -> Result<(Decoder<File>, Option<f64>), AppError> {
    let mut decoder = build_decoder(path, false)?;
    let duration = decoder.total_duration().map(|d| d.as_secs_f64());
    if start > 0.0 {
        let target = match duration {
            Some(d) => start.min(d),
            None => start,
        };
        if decoder.try_seek(Duration::from_secs_f64(target)).is_err() {
            // Точная перемотка не поддержана (например, сырой AAC) — грубая на свежем декодере.
            decoder = build_decoder(path, true)?;
            decoder
                .try_seek(Duration::from_secs_f64(target))
                .map_err(|e| {
                    AppError::new(AppErrorCode::Io, format!("Не удалось перемотать файл: {e}"))
                })?;
        }
    }
    Ok((decoder, duration))
}

impl Backend for RodioBackend {
    type Voice = RodioVoice;
    type Prepared = Prepared;

    fn prepare(path: &str, start: f64) -> Result<Prepared, AppError> {
        // Паника декодера при открытии не должна ронять поток команды.
        let r = std::panic::catch_unwind(|| open_decoder(path, start));
        match r {
            Ok(Ok((decoder, duration))) => Ok(Prepared { decoder, duration }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(decode_error("внутренняя ошибка декодера")),
        }
    }

    fn prepared_duration(p: &Prepared) -> Option<f64> {
        p.duration
    }

    fn start(
        &mut self,
        prepared: Prepared,
        start: f64,
        paused: bool,
        volume: f32,
    ) -> Result<Loaded<RodioVoice>, AppError> {
        self.ensure_sink()?;
        let Some(active) = self.sink.as_ref() else {
            return Err(no_device());
        };
        let duration = prepared.duration;
        let (source, ctl) = ControlledSource::new(prepared.decoder, paused, volume);
        active.sink.mixer().add(source);
        Ok(Loaded {
            voice: RodioVoice {
                ctl,
                base: start.min(duration.unwrap_or(start)),
            },
            duration,
        })
    }

    fn list_devices(&mut self) -> Result<Vec<AudioDevice>, AppError> {
        let host = cpal::default_host();
        let default = host.default_output_device().and_then(|d| device_name(&d));
        let devices = host.output_devices().map_err(|e| {
            AppError::new(
                AppErrorCode::Io,
                format!("Не удалось получить список аудиоустройств: {e}"),
            )
        })?;
        let mut result: Vec<AudioDevice> = Vec::new();
        for d in devices {
            let Some(name) = device_name(&d) else {
                continue;
            };
            // Ограничение: устройства идентифицируются по имени (контракт IPC — `name`), поэтому
            // несколько устройств с одинаковым именем сливаются в одно, выбирается первое.
            if result.iter().any(|x| x.name == name) {
                continue;
            }
            let is_default = default.as_deref() == Some(name.as_str());
            result.push(AudioDevice { name, is_default });
        }
        Ok(result)
    }

    fn open_device(&mut self, name: Option<&str>) -> Result<(), AppError> {
        let host = cpal::default_host();
        let device = match name {
            None => host.default_output_device().ok_or_else(no_device)?,
            Some(n) => host
                .output_devices()
                .map_err(Self::open_error)?
                .find(|d| device_name(d).as_deref() == Some(n))
                .ok_or_else(|| {
                    AppError::new(AppErrorCode::NotFound, "Аудиоустройство не найдено")
                })?,
        };
        let dev_name = device_name(&device).unwrap_or_default();
        let flag = self.stream_error.clone();
        let builder = DeviceSinkBuilder::from_device(device)
            .map_err(Self::open_error)?
            .with_error_callback(move |_e| flag.store(true, Ordering::SeqCst));
        let mut sink = builder.open_sink_or_fallback().map_err(Self::open_error)?;
        sink.log_on_drop(false);
        self.stream_error.store(false, Ordering::SeqCst);
        // Старый поток закрывается после того, как новый успешно открыт.
        self.sink = Some(ActiveSink {
            sink,
            device_name: dev_name,
        });
        self.desired = name.map(str::to_string);
        Ok(())
    }

    fn is_open(&self) -> bool {
        self.sink.is_some()
    }

    fn close_output(&mut self) {
        self.sink = None;
    }

    fn forget_device_choice(&mut self) {
        self.desired = None;
    }

    fn active_device(&self) -> Option<String> {
        self.sink.as_ref().map(|s| s.device_name.clone())
    }

    fn stream_error_pending(&self) -> bool {
        self.stream_error.load(Ordering::SeqCst)
    }

    fn clear_stream_error(&mut self) {
        self.stream_error.store(false, Ordering::SeqCst);
    }
}
