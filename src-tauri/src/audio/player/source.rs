//! Обёртка над источником: пауза, громкость и остановка с короткими нарастаниями/затуханиями
//! (без щелчков), счёт проигранных кадров и защита от паники декодера.
//!
//! Всё управление идёт через атомики, без блокировок: `next()` вызывается из потока вывода (cpal).
//! Пауза реализована здесь же (тишина, внутренний источник не читается), поэтому позиция считается
//! по кадрам, реально взятым из декодера, а не по таймеру.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::Source;
use rodio::{ChannelCount, SampleRate};

/// Длительность линейного изменения усиления (затухание, нарастание, пауза), секунды.
pub const FADE_SECONDS: f32 = 0.008;
/// Как часто (в сэмплах) публиковать счётчик кадров.
const PUBLISH_EVERY: u64 = 256;

pub struct Control {
    /// Громкость 0…1 (бит-представление `f32`); к сэмплам применяется квадрат (v·v).
    volume: AtomicU32,
    paused: AtomicBool,
    /// Голос отброшен: затухнуть и закончиться.
    stop: AtomicBool,
    /// Внутренний источник закончился.
    finished: AtomicBool,
    /// Внутренний источник запаниковал.
    failed: AtomicBool,
    /// Число сэмплов (по всем каналам), взятых из внутреннего источника.
    samples: AtomicU64,
    channels: u16,
    sample_rate: u32,
}

impl Control {
    pub fn set_volume(&self, v: f32) {
        self.volume
            .store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
    /// Проигранное с начала источника, секунды.
    pub fn elapsed(&self) -> f64 {
        let n = self.samples.load(Ordering::Relaxed) as f64;
        n / (self.channels.max(1) as f64 * self.sample_rate.max(1) as f64)
    }
}

pub struct ControlledSource<S: Source> {
    inner: S,
    ctl: Arc<Control>,
    gain: f32,
    step: f32,
    counted: u64,
    done: bool,
}

impl<S: Source> ControlledSource<S> {
    /// `paused` — начать с паузы (тишина, декодер не читается); `volume` — 0…1.
    pub fn new(inner: S, paused: bool, volume: f32) -> (Self, Arc<Control>) {
        let channels = inner.channels().get();
        let sample_rate = inner.sample_rate().get();
        let ctl = Arc::new(Control {
            volume: AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()),
            paused: AtomicBool::new(paused),
            stop: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            samples: AtomicU64::new(0),
            channels,
            sample_rate,
        });
        let step = 1.0 / (FADE_SECONDS * sample_rate as f32 * channels as f32).max(1.0);
        (
            Self {
                inner,
                ctl: ctl.clone(),
                gain: 0.0,
                step,
                counted: 0,
                done: false,
            },
            ctl,
        )
    }

    fn publish(&self) {
        self.ctl.samples.store(self.counted, Ordering::Relaxed);
    }
}

impl<S: Source> Iterator for ControlledSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.done {
            return None;
        }
        let stopping = self.ctl.stop.load(Ordering::Relaxed);
        let paused = self.ctl.paused.load(Ordering::Relaxed);
        let volume = f32::from_bits(self.ctl.volume.load(Ordering::Relaxed));
        let target = if stopping || paused {
            0.0
        } else {
            volume * volume
        };
        if self.gain < target {
            self.gain = (self.gain + self.step).min(target);
        } else if self.gain > target {
            self.gain = (self.gain - self.step).max(target);
        }
        if self.gain <= 0.0 && target <= 0.0 {
            if stopping {
                self.done = true;
                self.publish();
                return None;
            }
            if paused {
                // Тишина без чтения декодера; позицию публикуем для точного чтения на паузе.
                self.publish();
                return Some(0.0);
            }
        }
        match catch_unwind(AssertUnwindSafe(|| self.inner.next())) {
            Ok(Some(s)) => {
                self.counted += 1;
                if self.counted.is_multiple_of(PUBLISH_EVERY) {
                    self.publish();
                }
                Some(s * self.gain)
            }
            Ok(None) => {
                self.done = true;
                self.publish();
                self.ctl.finished.store(true, Ordering::Relaxed);
                None
            }
            Err(_) => {
                self.done = true;
                self.publish();
                self.ctl.failed.store(true, Ordering::Relaxed);
                self.ctl.finished.store(true, Ordering::Relaxed);
                None
            }
        }
    }
}

impl<S: Source> Source for ControlledSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }
    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::math::nz;

    /// Постоянный источник; паникует на сэмпле с номером `panic_at`.
    struct Const {
        left: u64,
        panic_at: Option<u64>,
        n: u64,
    }
    impl Iterator for Const {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.left == 0 {
                return None;
            }
            self.left -= 1;
            self.n += 1;
            if Some(self.n) == self.panic_at {
                panic!("тестовая паника декодера");
            }
            Some(1.0)
        }
    }
    impl Source for Const {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> ChannelCount {
            nz!(1)
        }
        fn sample_rate(&self) -> SampleRate {
            nz!(1000)
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    fn src(left: u64, panic_at: Option<u64>) -> Const {
        Const {
            left,
            panic_at,
            n: 0,
        }
    }

    #[test]
    fn decoder_panic_ends_track_and_sets_flag() {
        let (mut s, ctl) = ControlledSource::new(src(1000, Some(50)), false, 1.0);
        let got: Vec<f32> = std::iter::from_fn(|| s.next()).collect();
        assert_eq!(got.len(), 49);
        assert!(ctl.has_failed());
        assert!(ctl.is_finished());
        assert!(s.next().is_none());
    }

    #[test]
    fn natural_end_is_not_failure() {
        let (mut s, ctl) = ControlledSource::new(src(10, None), false, 1.0);
        assert_eq!(std::iter::from_fn(|| s.next()).count(), 10);
        assert!(ctl.is_finished());
        assert!(!ctl.has_failed());
        assert!((ctl.elapsed() - 0.010).abs() < 1e-9);
    }

    #[test]
    fn fades_in_and_applies_squared_volume() {
        // 1 кГц, фейд 8 мс = 8 сэмплов.
        let (mut s, _) = ControlledSource::new(src(100, None), false, 0.5);
        let v: Vec<f32> = std::iter::from_fn(|| s.next()).collect();
        assert!(v[0] < 0.2, "нарастание с нуля: {}", v[0]);
        assert!((v[99] - 0.25).abs() < 1e-6, "амплитуда v·v: {}", v[99]);
        assert!(v.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn pause_fades_out_then_silence_without_reading_inner() {
        let (mut s, ctl) = ControlledSource::new(src(10_000, None), false, 1.0);
        for _ in 0..50 {
            s.next();
        }
        ctl.set_paused(true);
        let v: Vec<f32> = (0..30).filter_map(|_| s.next()).collect();
        assert!(v.windows(2).all(|w| w[1] <= w[0]), "затухание монотонно");
        assert_eq!(*v.last().unwrap(), 0.0);
        let read_before = s.counted;
        let z: Vec<f32> = (0..20).filter_map(|_| s.next()).collect();
        assert!(z.iter().all(|x| *x == 0.0));
        let _ = read_before;
        // Тишина не продвигает позицию.
        let pos_a = ctl.elapsed();
        for _ in 0..100 {
            s.next();
        }
        assert_eq!(ctl.elapsed(), pos_a);
        ctl.set_paused(false);
        let r: Vec<f32> = (0..30).filter_map(|_| s.next()).collect();
        assert!(r[0] < 0.2 && *r.last().unwrap() == 1.0);
    }

    #[test]
    fn stop_fades_out_and_ends() {
        let (mut s, ctl) = ControlledSource::new(src(10_000, None), false, 1.0);
        for _ in 0..50 {
            s.next();
        }
        ctl.stop();
        let v: Vec<f32> = std::iter::from_fn(|| s.next()).collect();
        assert!(v.len() <= 10, "затухание ~8 сэмплов, получили {}", v.len());
        assert!(!ctl.is_finished(), "остановка — не естественный конец");
    }
}
