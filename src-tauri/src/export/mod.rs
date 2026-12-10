//! Контракт экспорта M3U8 (SPEC §8.2, §9.5).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::model::{AppError, AppErrorCode, ExportStructure, Section, Track, TrackId};

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub directory: String,
    pub library_root: Option<String>,
    pub set_name: String,
    pub structure: ExportStructure,
    pub sections: Vec<Section>,
    pub tracks: BTreeMap<TrackId, Track>,
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub written: Vec<String>,
    pub conflicts: Vec<String>,
    pub skipped: u32,
}

fn pending() -> AppError {
    AppError::new(AppErrorCode::Internal, "Экспорт ещё не подключён")
}

#[tauri::command]
pub async fn pick_export_directory(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    drop(app);
    Err(pending())
}

#[tauri::command]
pub async fn export_set(
    app: tauri::AppHandle,
    req: ExportRequest,
) -> Result<ExportReport, AppError> {
    drop((app, req));
    Err(pending())
}
