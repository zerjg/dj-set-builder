//! Расчёт пиков: декодирование symphonia целиком и сведение в `PEAK_COLUMNS` столбцов (TRK-02).
//!
//! Решения:
//! - каналы смешиваются в моно **средним арифметическим** — это то, что слышно в сумме (фазовые
//!   компенсации видны как провалы, как и на слух); `max |·|` по каналам завышал бы громкость;
//! - **без нормировки по треку**: значения масштабируются к полной шкале (±1.0 → ±127), поэтому
//!   громкость треков на форме волны сопоставима (для DJ важнее, чем «растянуть» тихий трек);
//! - столбцы равны по времени: сэмплы сначала сворачиваются в мелкие корзины (min, max), число
//!   корзин ограничено (при переполнении пары сливаются, размер корзины удваивается) — память
//!   не зависит от длины трека; в конце корзины раскладываются по столбцам по своему центру.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::audio::{PeaksErrorReason, PEAK_COLUMNS};

/// Предел числа корзин; при достижении пары сливаются.
const MAX_BINS: usize = 16384;

#[derive(Debug, Clone, Copy)]
struct Bin {
    min: f32,
    max: f32,
    frames: u64,
}

/// Потоковый накопитель корзин (min, max) по моно-кадрам.
pub(super) struct Binner {
    bin_frames: u64,
    bins: Vec<Bin>,
    cur: Option<Bin>,
    total: u64,
}

impl Binner {
    pub(super) fn new() -> Self {
        Self {
            bin_frames: 1,
            bins: Vec::new(),
            cur: None,
            total: 0,
        }
    }

    pub(super) fn total_frames(&self) -> u64 {
        self.total
    }

    pub(super) fn push(&mut self, s: f32) {
        let s = if s.is_finite() { s } else { 0.0 };
        self.total += 1;
        let cur = self.cur.get_or_insert(Bin {
            min: s,
            max: s,
            frames: 0,
        });
        cur.min = cur.min.min(s);
        cur.max = cur.max.max(s);
        cur.frames += 1;
        if cur.frames >= self.bin_frames {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if let Some(b) = self.cur.take() {
            self.bins.push(b);
            if self.bins.len() >= MAX_BINS {
                self.bins = self
                    .bins
                    .chunks(2)
                    .map(|c| Bin {
                        min: c.iter().map(|b| b.min).fold(f32::MAX, f32::min),
                        max: c.iter().map(|b| b.max).fold(f32::MIN, f32::max),
                        frames: c.iter().map(|b| b.frames).sum(),
                    })
                    .collect();
                self.bin_frames *= 2;
            }
        }
    }

    /// Итог: `2 × PEAK_COLUMNS` значений `i8` попарно (min, max). Пустой столбец (трек короче
    /// 1000 кадров) повторяет предыдущий.
    pub(super) fn finish(mut self) -> Vec<i8> {
        self.flush();
        let mut cols: Vec<Option<(f32, f32)>> = vec![None; PEAK_COLUMNS];
        let total = self.total.max(1);
        let mut start = 0u64;
        for b in &self.bins {
            let center = start + b.frames / 2;
            start += b.frames;
            let c = ((center as u128 * PEAK_COLUMNS as u128) / total as u128) as usize;
            let c = c.min(PEAK_COLUMNS - 1);
            cols[c] = Some(match cols[c] {
                Some((mn, mx)) => (mn.min(b.min), mx.max(b.max)),
                None => (b.min, b.max),
            });
        }
        let mut out = Vec::with_capacity(PEAK_COLUMNS * 2);
        let mut prev = (0.0, 0.0);
        for c in cols {
            let (mn, mx) = c.unwrap_or(prev);
            prev = (mn, mx);
            out.push(quantize(mn));
            out.push(quantize(mx));
        }
        out
    }
}

/// ±1.0 → ±127 (с насыщением).
pub(super) fn quantize(v: f32) -> i8 {
    (v * 127.0).round().clamp(-127.0, 127.0) as i8
}

fn map_io(e: &std::io::Error) -> PeaksErrorReason {
    match e.kind() {
        std::io::ErrorKind::NotFound => PeaksErrorReason::NotFound,
        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidData => {
            PeaksErrorReason::Decode
        }
        _ => PeaksErrorReason::Io,
    }
}

fn map_sym(e: &SymError) -> PeaksErrorReason {
    match e {
        SymError::IoError(io) => map_io(io),
        _ => PeaksErrorReason::Decode,
    }
}

/// Доля известного числа кадров, ниже которой результат считается неполным.
const MIN_COMPLETENESS: f64 = 0.99;

/// Подряд идущих ошибок демультиплексора, после которых сдаёмся (защита от вечного цикла).
const MAX_CONSECUTIVE_ERRORS: u32 = 1000;

fn make_decoder(format: &dyn FormatReader) -> Result<(Box<dyn Decoder>, u32), PeaksErrorReason> {
    let track = format.default_track().ok_or(PeaksErrorReason::Decode)?;
    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| map_sym(&e))?;
    Ok((decoder, track.id))
}

/// Декодирует файл целиком. Возвращает `(peaks, duration)`. Файл только читается (NFR-06).
#[cfg(test)]
pub fn compute(path: &Path) -> Result<(Vec<i8>, f64), PeaksErrorReason> {
    compute_with(path, &open_file)
}

/// Способ открыть источник (в тестах подменяется обёрткой с обрывом чтения).
pub type Opener = dyn Fn(&Path) -> std::io::Result<Box<dyn MediaSource>>;

pub fn open_file(path: &Path) -> std::io::Result<Box<dyn MediaSource>> {
    Ok(Box::new(File::open(path)?))
}

/// Правила чтения (§9.2): нормальный конец — только конец потока (`UnexpectedEof` в symphonia 0.5)
/// и ошибка декодирования пакета (пакет пропускается); прочие ошибки ввода-вывода — `Io`, результат
/// не годится для кэша. `ResetRequired` — декодер пересоздаётся (цепочки Ogg).
pub fn compute_with(path: &Path, open: &Opener) -> Result<(Vec<i8>, f64), PeaksErrorReason> {
    let source = open(path).map_err(|e| map_io(&e))?;
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    // gapless: длительность совпадает с плеером (rodio декодирует с gapless, D-20).
    let fmt_opts = FormatOptions {
        enable_gapless: true,
        ..FormatOptions::default()
    };
    let mut format = symphonia::default::get_probe()
        .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
        .map_err(|e| map_sym(&e))?
        .format;
    let (mut decoder, mut track_id) = make_decoder(format.as_ref())?;
    let expected_frames = format.default_track().and_then(|t| t.codec_params.n_frames);
    let mut broke_other = false;

    let mut binner = Binner::new();
    let mut rate: Option<u32> = None;
    let mut buf: Option<SampleBuffer<f32>> = None;
    let mut errors = 0u32;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::IoError(e)) => return Err(map_io(&e)),
            Err(SymError::ResetRequired) => {
                let (d, t) = make_decoder(format.as_ref())?;
                decoder = d;
                track_id = t;
                continue;
            }
            Err(SymError::DecodeError(_)) => {
                errors += 1;
                if errors > MAX_CONSECUTIVE_ERRORS {
                    break;
                }
                continue;
            }
            // Прочее (Unsupported, Limit): берём прочитанное, если оно есть и полное (см. ниже).
            Err(_) => {
                broke_other = true;
                break;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                errors = 0;
                let spec = *decoded.spec();
                rate.get_or_insert(spec.rate);
                let ch = spec.channels.count().max(1);
                let need = decoded.capacity() as u64;
                if buf
                    .as_ref()
                    .map(|b| (b.capacity() as u64) < need * ch as u64)
                    != Some(false)
                {
                    buf = Some(SampleBuffer::new(need, spec));
                }
                if let Some(b) = buf.as_mut() {
                    b.copy_interleaved_ref(decoded);
                    for frame in b.samples().chunks_exact(ch) {
                        binner.push(frame.iter().sum::<f32>() / ch as f32);
                    }
                }
            }
            Err(SymError::DecodeError(_)) => {}
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
            Err(SymError::IoError(e)) => return Err(map_io(&e)),
            Err(SymError::ResetRequired) => {
                let (d, t) = make_decoder(format.as_ref())?;
                decoder = d;
                track_id = t;
            }
            Err(_) => {
                broke_other = true;
                break;
            }
        }
    }
    let rate = rate.filter(|r| *r > 0).ok_or(PeaksErrorReason::Decode)?;
    if binner.total_frames() == 0 {
        return Err(PeaksErrorReason::Decode);
    }
    // Чтение оборвалось не концом потока (Unsupported, Limit) и прочитано меньше 99 % известного
    // числа кадров — результат неполный, в кэш не годится. При нормальном конце потока `n_frames`
    // не сверяем: для MP3 без Xing/VBRI и WAV с неверным заголовком это лишь оценка.
    if broke_other {
        if let Some(n) = expected_frames.filter(|n| *n > 0) {
            if (binner.total_frames() as f64) < n as f64 * MIN_COMPLETENESS {
                return Err(PeaksErrorReason::Decode);
            }
        }
    }
    let duration = binner.total_frames() as f64 / rate as f64;
    Ok((binner.finish(), duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_scales_and_saturates() {
        assert_eq!(quantize(1.0), 127);
        assert_eq!(quantize(-1.0), -127);
        assert_eq!(quantize(0.0), 0);
        assert_eq!(quantize(0.5), 64);
        assert_eq!(quantize(3.0), 127);
        assert_eq!(quantize(-3.0), -127);
    }

    #[test]
    fn columns_are_equal_in_time() {
        // Первая половина тихая, вторая громкая.
        let mut b = Binner::new();
        for i in 0..100_000 {
            b.push(if i < 50_000 { 0.1 } else { 1.0 });
        }
        let p = b.finish();
        assert_eq!(p.len(), PEAK_COLUMNS * 2);
        assert_eq!(p[2 * 100 + 1], quantize(0.1));
        assert_eq!(p[2 * 900 + 1], 127);
        assert_eq!(p[2 * 499 + 1], quantize(0.1));
        assert_eq!(p[2 * 501 + 1], 127);
    }

    #[test]
    fn min_and_max_per_column() {
        let mut b = Binner::new();
        for i in 0..4000 {
            b.push(if i % 4 == 0 { -0.5 } else { 0.25 });
        }
        let p = b.finish();
        for c in 0..PEAK_COLUMNS {
            assert_eq!(p[2 * c], quantize(-0.5));
            assert_eq!(p[2 * c + 1], quantize(0.25));
        }
    }

    #[test]
    fn long_input_merges_bins() {
        let mut b = Binner::new();
        for i in 0..3_000_000u32 {
            b.push(((i as f32) * 0.01).sin() * 0.8);
        }
        assert!(b.bins.len() < MAX_BINS);
        let p = b.finish();
        assert!(p.iter().all(|v| (-127..=127).contains(v)));
        assert!(p[1] > 90 && p[0] < -90);
    }

    #[test]
    fn short_input_fills_empty_columns() {
        let mut b = Binner::new();
        for _ in 0..10 {
            b.push(0.5);
        }
        let p = b.finish();
        assert_eq!(p.len(), 2000);
        assert!(p.chunks(2).all(|c| c[1] == quantize(0.5)));
    }

    #[test]
    fn non_finite_samples_are_silence() {
        let mut b = Binner::new();
        b.push(f32::NAN);
        b.push(f32::INFINITY);
        let p = b.finish();
        assert!(p.iter().all(|v| *v == 0));
    }
}
