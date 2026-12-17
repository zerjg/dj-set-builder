//! Замеры для NFR-01, NFR-03, NFR-04: строки `[perf] …` в stderr (§12).
//!
//! Видны при запуске из терминала (`npm run tauri dev` или бинарник внутри `.app`/`.exe`).
//! Звуковой поток только пишет атомики; печатает поток движка плеера.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static START: OnceLock<Instant> = OnceLock::new();
/// Наносекунды от `START` (0 — нет значения).
static PLAY_REQUESTED: AtomicU64 = AtomicU64::new(0);
static FIRST_SAMPLE: AtomicU64 = AtomicU64::new(0);
static FIRST_VISIBLE_PEAKS: AtomicBool = AtomicBool::new(false);

/// Точка отсчёта NFR-04: вызывается первой строкой `run()`.
pub fn init() {
    START.get_or_init(Instant::now);
}

fn since_start() -> Duration {
    START.get_or_init(Instant::now).elapsed()
}

/// Ненулевые наносекунды от старта: 0 зарезервирован под «нет значения».
fn now_ns() -> u64 {
    u64::try_from(since_start().as_nanos())
        .unwrap_or(u64::MAX)
        .max(1)
}

pub fn ms(d: Duration) -> String {
    format!("{:.0} мс", d.as_secs_f64() * 1000.0)
}

/// NFR-04: этап запуска, время от старта процесса.
pub fn startup(label: &str) {
    eprintln!("[perf] {label}: {} от старта", ms(since_start()));
}

/// NFR-04: первый запрос пиков видимых строк — интерфейс отрисован и показывает треки.
pub fn first_visible_peaks() {
    if !FIRST_VISIBLE_PEAKS.swap(true, Ordering::Relaxed) {
        startup("первый запрос пиков видимых строк");
    }
}

/// NFR-03: UI запросил воспроизведение (`player_play`).
pub fn play_requested() {
    FIRST_SAMPLE.store(0, Ordering::Relaxed);
    PLAY_REQUESTED.store(now_ns(), Ordering::Relaxed);
}

/// NFR-03: звуковой поток взял первый сэмпл нового голоса. Без блокировок и вывода.
pub fn first_sample() {
    if PLAY_REQUESTED.load(Ordering::Relaxed) != 0 {
        let _ = FIRST_SAMPLE.compare_exchange(0, now_ns(), Ordering::Relaxed, Ordering::Relaxed);
    }
}

/// Задержка «запрос → первый сэмпл», если она измерена с прошлого вызова.
fn take_play_latency() -> Option<Duration> {
    let first = FIRST_SAMPLE.load(Ordering::Relaxed);
    if first == 0 {
        return None;
    }
    let requested = PLAY_REQUESTED.swap(0, Ordering::Relaxed);
    FIRST_SAMPLE.store(0, Ordering::Relaxed);
    (requested != 0).then(|| Duration::from_nanos(first.saturating_sub(requested)))
}

/// Печать NFR-03 из потока движка (такт плеера).
pub fn report_play_latency() {
    if let Some(d) = take_play_latency() {
        eprintln!(
            "[perf] клик → первый сэмпл в выходе: {} (без задержки самого устройства)",
            ms(d)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_latency_is_measured_once_per_request() {
        init();
        assert_eq!(take_play_latency(), None);
        first_sample();
        assert_eq!(take_play_latency(), None, "без запроса не меряем");
        play_requested();
        std::thread::sleep(Duration::from_millis(2));
        first_sample();
        first_sample();
        let d = take_play_latency().unwrap();
        assert!(d >= Duration::from_millis(2));
        assert_eq!(take_play_latency(), None);
    }
}
