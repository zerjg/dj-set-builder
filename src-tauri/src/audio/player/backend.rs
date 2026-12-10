//! Бэкенд вывода на rodio 0.23 (декодер symphonia 0.5.x внутри rodio) и cpal 0.18.
//! Создаётся и живёт в потоке движка: поток cpal может быть `!Send`.

use std::fs::File;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait};
use rodio::decoder::DecoderBuilder;
use rodio::stream::{DeviceSinkBuilder, MixerDeviceSink};
use rodio::{Player, Source};

use super::logic::{Backend, Loaded, Voice};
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

pub struct RodioVoice {
    player: Player,
    /// Позиция, с которой начат источник (seek выполнен до `append`).
    base: f64,
}

impl Voice for RodioVoice {
    fn position(&self) -> f64 {
        self.base + self.player.get_pos().as_secs_f64()
    }
    fn is_finished(&self) -> bool {
        self.player.empty()
    }
    fn set_paused(&mut self, paused: bool) {
        if paused {
            self.player.pause();
        } else {
            self.player.play();
        }
    }
    fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(volume);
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

/// Открыть файл и подготовить декодер, уже стоящий на `start`.
pub fn open_decoder(
    path: &str,
    start: f64,
) -> Result<(rodio::decoder::Decoder<File>, Option<f64>), AppError> {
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
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    let build = |coarse: bool| -> Result<_, AppError> {
        let f = file.try_clone().map_err(decode_error)?;
        let mut b = DecoderBuilder::new()
            .with_data(f)
            .with_byte_len(len)
            .with_gapless(true)
            .with_coarse_seek(coarse);
        if let Some(ext) = &ext {
            b = b.with_hint(ext);
        }
        b.build().map_err(decode_error)
    };

    let mut decoder = build(false)?;
    let duration = decoder.total_duration().map(|d| d.as_secs_f64());
    if start > 0.0 {
        let target = match duration {
            Some(d) => start.min(d),
            None => start,
        };
        if decoder.try_seek(Duration::from_secs_f64(target)).is_err() {
            // Точная перемотка не поддержана (например, сырой AAC) — пробуем грубую с чистого листа.
            use std::io::Seek;
            let mut f2 = file.try_clone().map_err(decode_error)?;
            f2.rewind().map_err(decode_error)?;
            decoder = build(true)?;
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

    fn load(
        &mut self,
        path: &str,
        start: f64,
        paused: bool,
        volume: f32,
    ) -> Result<Loaded<RodioVoice>, AppError> {
        self.ensure_sink()?;
        let (decoder, duration) = open_decoder(path, start)?;
        let Some(active) = self.sink.as_ref() else {
            return Err(no_device());
        };
        let player = Player::connect_new(active.sink.mixer());
        player.set_volume(volume);
        if paused {
            player.pause();
        }
        player.append(decoder);
        Ok(Loaded {
            voice: RodioVoice {
                player,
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
