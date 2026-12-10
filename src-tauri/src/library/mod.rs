//! Библиотека: выбор папки, сканирование, теги, слежение (SPEC §6.1, LIB-01…08).
//!
//! КОНТРАКТ ЭТАПА 2 (зафиксирован координатором; сигнатуры и типы не менять без согласования):
//!
//! Команды:
//! - `pick_library_root() -> Result<Option<String>, AppError>` — нативный диалог выбора папки (LIB-01).
//!   `None`, если пользователь отменил. Не блокирует главный поток.
//! - `scan_library(root) -> Result<LibraryScan, AppError>` — быстрое сканирование по именам (LIB-02, LIB-04).
//!   Возвращает дерево и треки без тегов (`title`/`artist`/`duration`… отсутствуют).
//!   Побочные эффекты: отменяет предыдущее сканирование и слежение, запускает фоновую загрузку тегов
//!   (события `library:meta`) и слежение за папкой (события `library:changed`).
//!   Повторный вызов с тем же корнем — «Пересканировать» (LIB-06).
//!
//! События (каждое несёт `scanId` того сканирования, к которому относится; UI игнорирует чужие):
//! - `library:meta` — `LibraryMetaEvent { scanId, tracks }` — пачки треков с тегами.
//! - `library:changed` — `LibraryChangedEvent { scanId, tree, added, removed }` — новое дерево после
//!   изменений на диске (LIB-05). `added` — новые треки без тегов (теги придут через `library:meta`),
//!   `removed` — id исчезнувших треков.

use serde::Serialize;
use specta::Type;

use crate::model::{AppError, AppErrorCode, FolderNode, Track, TrackId};

/// Результат `scan_library`.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScan {
    /// Номер сканирования, растёт с каждым вызовом `scan_library`.
    pub scan_id: u32,
    /// Корень в нормализованном виде (D-17).
    pub root: String,
    pub tree: FolderNode,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "library:meta")]
pub struct LibraryMetaEvent {
    pub scan_id: u32,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "library:changed")]
pub struct LibraryChangedEvent {
    pub scan_id: u32,
    pub tree: FolderNode,
    pub added: Vec<Track>,
    pub removed: Vec<TrackId>,
}

#[tauri::command]
pub async fn pick_library_root(_app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    Err(AppError::new(AppErrorCode::Internal, "не реализовано"))
}

#[tauri::command]
pub async fn scan_library(_app: tauri::AppHandle, root: String) -> Result<LibraryScan, AppError> {
    let _ = root;
    Err(AppError::new(AppErrorCode::Internal, "не реализовано"))
}
