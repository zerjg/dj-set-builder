//! Контракты сессии и файлов из ОС (SPEC §8.2, §9.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::model::{AppError, AppErrorCode, Entry, ExportStructure, Section, Track, TrackId};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub version: u32,
    pub created_at: String,
    pub set_name: String,
    pub library_root: Option<String>,
    pub tracks: BTreeMap<TrackId, Track>,
    pub custom_playlist: Vec<Entry>,
    pub sections: Vec<Section>,
    pub ui: SessionUi,
    pub settings: SessionSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionUi {
    pub library_panel_collapsed: bool,
    pub playlist_panel_collapsed: bool,
    pub expanded_folders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionSettings {
    pub volume: f64,
    pub audio_device: Option<String>,
    pub export_structure: ExportStructure,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionLoad {
    pub session: Option<Session>,
    pub notice: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExpandedPaths {
    pub tracks: Vec<Track>,
    pub skipped: u32,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[tauri_specta(event_name = "session:close-requested")]
pub struct SessionCloseRequested;

fn pending() -> AppError {
    AppError::new(AppErrorCode::Internal, "Работа с сессией ещё не подключена")
}

#[tauri::command]
pub async fn expand_paths(paths: Vec<String>) -> Result<ExpandedPaths, AppError> {
    drop(paths);
    Err(pending())
}

#[tauri::command]
pub async fn session_load(app: tauri::AppHandle) -> Result<SessionLoad, AppError> {
    drop(app);
    Err(pending())
}

#[tauri::command]
pub async fn session_save(app: tauri::AppHandle, session: Session) -> Result<(), AppError> {
    drop((app, session));
    Err(pending())
}

#[tauri::command]
pub async fn session_close(
    app: tauri::AppHandle,
    session: Option<Session>,
) -> Result<(), AppError> {
    drop((app, session));
    Err(pending())
}
