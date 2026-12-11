//! Общая модель данных, которая ходит через IPC (SPEC §7, §8.2–8.3).
//! Контракт между Rust и UI: менять только вместе с SPEC.md.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Идентификатор трека — нормализованный абсолютный путь (D-17).
pub type TrackId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TrackSource {
    Library,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TrackStatus {
    Ok,
    Missing,
}

/// Трек (SPEC §7). Необязательные поля в TS — `T | null` (D-17).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: TrackId,
    /// Абсолютный путь в нативном формате ОС.
    pub path: String,
    /// Размер в байтах. В TS — `number` (точно до 2^53), без BigInt.
    #[specta(type = u32)]
    pub size: u64,
    /// Время изменения, unix ms. В TS — `number`.
    #[specta(type = u32)]
    pub mtime: u64,
    pub source: TrackSource,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// Длительность, секунды.
    pub duration: Option<f64>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub status: TrackStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SectionId {
    Welcome,
    Opening,
    WarmUp,
    BuildUp,
    Peak,
    Descent,
    Grounding,
}

impl SectionId {
    /// Секции по умолчанию в порядке SPEC §5.3 (номер секции — индекс, с 0): id, название, цвет.
    /// Те же значения задаёт UI в `src/config/sections.ts`.
    pub const DEFAULTS: [(SectionId, &'static str, &'static str); 7] = [
        (SectionId::Welcome, "Welcome", "#D97BA6"),
        (SectionId::Opening, "Opening", "#2BB3A3"),
        (SectionId::WarmUp, "Warm-up", "#7CB342"),
        (SectionId::BuildUp, "Build-up", "#F28C28"),
        (SectionId::Peak, "Peak", "#E0245E"),
        (SectionId::Descent, "Descent", "#E8B923"),
        (SectionId::Grounding, "Grounding", "#5B5BD6"),
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub entry_id: String,
    pub track_id: TrackId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: SectionId,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ExportStructure {
    Full,
    Sections,
    Both,
}

/// Узел дерева библиотеки (SPEC §7, LIB-02).
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderNode {
    pub name: String,
    pub path: String,
    pub folders: Vec<FolderNode>,
    pub files: Vec<TrackId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppErrorCode {
    /// Путь не существует.
    NotFound,
    /// Путь не является папкой.
    NotADirectory,
    /// Нет прав доступа.
    PermissionDenied,
    /// Прочая ошибка ввода-вывода.
    Io,
    /// Запрос устарел: уже начато сканирование с бо́льшим `scanId` (D-18).
    Superseded,
    /// Внутренняя ошибка.
    Internal,
}

/// Ошибка команды. `message` — для пользователя, по-русски.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: AppErrorCode,
    pub message: String,
}

impl AppError {
    pub fn new(code: AppErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}
