// Точка входа IPC. Код приложения импортирует отсюда (`@/ipc`), а не из `./bindings`.
// tauri-specta делит типы на `_Serialize` (то, что отдаёт Rust) и `_Deserialize`
// (то, что Rust принимает). UI получает данные из Rust, поэтому основные имена
// указывают на `_Serialize`-варианты.
export { commands, events, tauriEvents } from "./bindings";
export type {
  AppInfo,
  AppError,
  AppErrorCode,
  FolderNode,
  TrackSource,
  TrackStatus,
  Track_Serialize as Track,
  LibraryScan_Serialize as LibraryScan,
  LibraryMetaEvent_Serialize as LibraryMetaEvent,
  LibraryChangedEvent_Serialize as LibraryChangedEvent,
  Peaks,
  PeaksPriority,
  PeaksErrorEvent,
  PeaksErrorReason,
  PlayerStateEvent_Serialize as PlayerStateEvent,
  PlayerEndedEvent,
  DeviceLostEvent,
  AudioDevice,
  Entry,
  Section,
  SectionId,
  ExportStructure,
  ExpandedPaths_Serialize as ExpandedPaths,
  ExportRequest_Deserialize as ExportRequest,
  ExportReport,
  ExportFormat,
  Session_Deserialize as Session,
  SessionLoad_Serialize as SessionLoad,
  MenuAction,
  MenuActionEvent,
  SessionSettings_Deserialize as SessionSettings,
  SessionUi,
} from "./bindings";
