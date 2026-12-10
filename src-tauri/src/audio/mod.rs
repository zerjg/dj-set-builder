//! Звук: пики, кэш пиков, плеер, аудиоустройства (SPEC §6.2, PLY-01…09, TRK-02…06, §9.2, NFR-02, NFR-03).
//!
//! КОНТРАКТ ЭТАПА 3 (зафиксирован координатором; сигнатуры, типы и имена событий не менять без согласования).
//!
//! Пики:
//! - `request_peaks(ids, priority)` — поставить расчёт в очередь. `Visible` — в начало очереди (видимые
//!   строки), `Background` — ЗАМЕНЯЕТ фоновую очередь целиком. Уже посчитанные (в кэше) отдаются сразу
//!   событием `peaks:ready`. Повторные id не дублируются.
//! - `get_peaks(id)` — взять пики из кэша (память или диск), без расчёта.
//! - `clear_peaks_cache()` — очистить кэш на диске и в памяти (CFG-04).
//! - События: `peaks:ready` (`Peaks`), `peaks:error` (`PeaksErrorEvent`) — расчёт невозможен
//!   (файл не найден, не декодируется, облачный файл без локальной копии — LIB-04).
//!
//! Плеер (один на приложение, PLY-01):
//! - `player_play(id, position)` — открыть трек `id` (это путь, D-17) и играть с `position` секунд
//!   (PLY-02, PLY-04: с начала — `position = 0`). Предыдущий трек останавливается.
//! - `player_toggle()` — пауза / продолжение текущего трека (PLY-04). Без трека — ничего.
//! - `player_seek(position)` — перемотка текущего трека (PLY-03). Без трека — ничего.
//! - `player_stop()` — остановить и забыть текущий трек.
//! - `player_set_volume(volume)` — 0.0…1.0 (PLY-07).
//! - События: `player:state` (`PlayerStateEvent`) ~10 раз/с во время воспроизведения и сразу при любом
//!   изменении состояния; `player:ended` (`PlayerEndedEvent`) — трек доиграл (PLY-06: плеер остановлен,
//!   `trackId` в состоянии сохраняется, `position = duration`, `playing = false`).
//!
//! Устройства (PLY-08):
//! - `list_audio_devices()` — выходы; `set_audio_device(name)` — `None` = системный по умолчанию.
//!   Если играл трек — продолжает с той же позиции на новом устройстве.
//! - Событие `player:device-lost` (`DeviceLostEvent`) — выбранное устройство пропало, плеер перешёл на
//!   системное.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::model::TrackId;

/// Число столбцов пиков на трек (§9.2).
pub const PEAK_COLUMNS: usize = 1000;

/// Пики трека. `peaks` — `2 × PEAK_COLUMNS` значений `i8`, попарно `min, max` по столбцам
/// (§8.3, §9.2). `duration` — точная длительность из декодера, секунды.
#[derive(Debug, Clone, PartialEq, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "peaks:ready")]
pub struct Peaks {
    pub id: TrackId,
    pub peaks: Vec<i8>,
    pub duration: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PeaksPriority {
    Visible,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PeaksErrorReason {
    /// Файла нет на диске.
    NotFound,
    /// Формат не декодируется или файл повреждён.
    Decode,
    /// Облачный файл без локальной копии: не скачиваем (LIB-04).
    Cloud,
    /// Прочая ошибка ввода-вывода.
    Io,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "peaks:error")]
pub struct PeaksErrorEvent {
    pub id: TrackId,
    pub reason: PeaksErrorReason,
}

#[derive(Debug, Clone, PartialEq, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "player:state")]
pub struct PlayerStateEvent {
    /// Текущий трек; `None` — плеер пуст (после `player_stop` или при запуске, PLY-09).
    pub track_id: Option<TrackId>,
    pub playing: bool,
    /// Файл `track_id` открывается (облако, медленный носитель — PLY-10, D-22); звука ещё нет.
    pub loading: bool,
    /// Позиция, секунды.
    pub position: f64,
    /// Длительность текущего трека из декодера, если известна.
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "player:ended")]
pub struct PlayerEndedEvent {
    pub track_id: TrackId,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "player:device-lost")]
pub struct DeviceLostEvent {
    /// Имя пропавшего устройства.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub name: String,
    pub is_default: bool,
}

pub mod peaks;
pub mod player;

/// Инициализация состояния звука при старте приложения (вызывается из `lib.rs` в `setup`).
pub fn init(app: &tauri::AppHandle) {
    peaks::init(app);
    player::init(app);
}

/// Сброс при загрузке страницы webview (D-18): плеер остановлен, устройство системное, очереди пиков пусты.
pub fn reset(app: &tauri::AppHandle) {
    peaks::reset(app);
    player::reset(app);
}
