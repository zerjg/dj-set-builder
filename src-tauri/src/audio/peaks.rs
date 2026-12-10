//! Пики: очередь расчёта, декодирование, кэш (§9.2, NFR-02, TRK-02, TRK-05). Команды — контракт в `super`.

use super::{todo_err, Peaks, PeaksPriority};
use crate::model::{AppError, TrackId};

/// Инициализация очереди и пула расчёта пиков, кэша (`app.manage(...)`, фоновые потоки).
pub fn init(app: &tauri::AppHandle) {
    let _ = app;
}

#[tauri::command]
pub async fn request_peaks(
    _app: tauri::AppHandle,
    ids: Vec<TrackId>,
    priority: PeaksPriority,
) -> Result<(), AppError> {
    let _ = (ids, priority);
    Err(todo_err())
}

#[tauri::command]
pub async fn get_peaks(_app: tauri::AppHandle, id: TrackId) -> Result<Option<Peaks>, AppError> {
    let _ = id;
    Err(todo_err())
}

#[tauri::command]
pub async fn clear_peaks_cache(_app: tauri::AppHandle) -> Result<(), AppError> {
    Err(todo_err())
}
