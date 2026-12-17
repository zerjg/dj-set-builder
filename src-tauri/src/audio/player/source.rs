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
    /// Отдаём тишину (пауза), целыми кадрами.
    silent: bool,
    /// Номер сэмпла в текущем кадре (0 — граница кадра).
    phase: u16,
    channels: u16,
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
                silent: false,
                phase: 0,
                channels: channels.max(1),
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
        // Вход в тишину, выход из неё и завершение — только на границе кадра, иначе после паузы
        // каналы поменялись бы местами (L/R со сдвигом на сэмпл).
        if self.phase == 0 {
            if stopping && self.gain <= 0.0 {
                self.done = true;
                self.publish();
                return None;
            }
            if self.silent {
                if paused {
                    self.publish();
                } else {
                    self.silent = false;
                }
            } else if paused && self.gain <= 0.0 {
                self.silent = true;
                self.publish();
            }
        }
        if self.silent {
            // Тишина целыми кадрами без чтения декодера.
            self.phase = (self.phase + 1) % self.channels;
            return Some(0.0);
        }
        match catch_unwind(AssertUnwindSafe(|| self.inner.next())) {
            Ok(Some(s)) => {
                if self.counted == 0 {
                    crate::perf::first_sample();
                }
                self.counted += 1;
                self.phase = (self.phase + 1) % self.channels;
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
        if self.silent {
            return None;
        }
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

    /// Стерео: чётные сэмплы +1 (L), нечётные −1 (R).
    struct Stereo {
        n: u64,
        left: u64,
    }
    impl Iterator for Stereo {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.left == 0 {
                return None;
            }
            self.left -= 1;
            self.n += 1;
            Some(if self.n % 2 == 1 { 1.0 } else { -1.0 })
        }
    }
    impl Source for Stereo {
        fn current_span_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> ChannelCount {
            nz!(2)
        }
        fn sample_rate(&self) -> SampleRate {
            nz!(1000)
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    fn assert_lr_intact(out: &[f32]) {
        for (i, v) in out.iter().enumerate() {
            if i % 2 == 0 {
                assert!(*v >= 0.0, "L ожидался на {i}, получили {v}");
            } else {
                assert!(*v <= 0.0, "R ожидался на {i}, получили {v}");
            }
        }
    }

    #[test]
    fn pause_keeps_channel_order_for_any_pause_length() {
        for pre in [0usize, 1, 7, 40, 41] {
            for pause_len in [1usize, 2, 5, 6, 33, 100, 101] {
                for start_paused in [false, true] {
                    let (mut s, ctl) = ControlledSource::new(
                        Stereo {
                            n: 0,
                            left: 100_000,
                        },
                        start_paused,
                        1.0,
                    );
                    let mut out = Vec::new();
                    if start_paused {
                        for _ in 0..pause_len {
                            out.extend(s.next());
                        }
                        ctl.set_paused(false);
                    }
                    for _ in 0..pre {
                        out.extend(s.next());
                    }
                    ctl.set_paused(true);
                    for _ in 0..pause_len {
                        out.extend(s.next());
                    }
                    ctl.set_paused(false);
                    for _ in 0..80 {
                        out.extend(s.next());
                    }
                    assert_lr_intact(&out);
                    assert!(out.iter().any(|v| *v > 0.9), "звук вернулся");
                }
            }
        }
    }

    #[test]
    fn stop_ends_on_frame_boundary() {
        for pre in [10usize, 11] {
            let (mut s, ctl) = ControlledSource::new(
                Stereo {
                    n: 0,
                    left: 100_000,
                },
                false,
                1.0,
            );
            let mut out: Vec<f32> = (0..pre).filter_map(|_| s.next()).collect();
            ctl.stop();
            out.extend(std::iter::from_fn(|| s.next()));
            assert_eq!(out.len() % 2, 0, "pre={pre}");
            assert_lr_intact(&out);
        }
    }

    #[test]
    fn paused_source_reports_unknown_span() {
        let (mut s, ctl) = ControlledSource::new(Stereo { n: 0, left: 1000 }, false, 1.0);
        ctl.set_paused(true);
        for _ in 0..40 {
            s.next();
        }
        assert_eq!(s.current_span_len(), None);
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
