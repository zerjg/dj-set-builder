//! Плеер и аудиоустройства (PLY-01…09, NFR-03). Команды — контракт в `super`.

use super::{todo_err, AudioDevice};
use crate::model::{AppError, TrackId};

/// Инициализация аудиопотока плеера, отслеживания устройств (`app.manage(...)`, фоновые потоки).
pub fn init(app: &tauri::AppHandle) {
    let _ = app;
}

#[tauri::command]
pub async fn player_play(
    _app: tauri::AppHandle,
    id: TrackId,
    position: f64,
) -> Result<(), AppError> {
    let _ = (id, position);
    Err(todo_err())
}

#[tauri::command]
pub async fn player_toggle(_app: tauri::AppHandle) -> Result<(), AppError> {
    Err(todo_err())
}

#[tauri::command]
pub async fn player_seek(_app: tauri::AppHandle, position: f64) -> Result<(), AppError> {
    let _ = position;
    Err(todo_err())
}

#[tauri::command]
pub async fn player_stop(_app: tauri::AppHandle) -> Result<(), AppError> {
    Err(todo_err())
}

#[tauri::command]
pub async fn player_set_volume(_app: tauri::AppHandle, volume: f64) -> Result<(), AppError> {
    let _ = volume;
    Err(todo_err())
}

#[tauri::command]
pub async fn list_audio_devices(_app: tauri::AppHandle) -> Result<Vec<AudioDevice>, AppError> {
    Err(todo_err())
}

#[tauri::command]
pub async fn set_audio_device(
    _app: tauri::AppHandle,
    name: Option<String>,
) -> Result<(), AppError> {
    let _ = name;
    Err(todo_err())
}
