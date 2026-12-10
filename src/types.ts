export type TrackId = string; // нормализованный абсолютный путь
export type EntryId = string; // uuid
/** Идентификаторы секций (SPEC §7). */
export type SectionId = "flowing" | "staccato" | "chaos" | "lyrical" | "stillness";

export interface Track {
  id: TrackId;
  path: string; // абсолютный, нативный формат ОС
  size: number; // байты
  mtime: number; // unix ms
  source: "library" | "external";
  title?: string;
  artist?: string;
  duration?: number; // секунды
  bpm?: number;
  key?: string;
  status: "ok" | "missing";
}

export interface Entry {
  entryId: EntryId;
  trackId: TrackId;
}

export interface Section {
  id: SectionId;
  name: string;
  color: string; // #RRGGBB
  collapsed: boolean;
  entries: Entry[];
}

export interface FolderNode {
  name: string;
  path: string;
  folders: FolderNode[];
  files: TrackId[];
}

export interface PlayerState {
  // не сохраняется
  trackId?: TrackId;
  playing: boolean;
  position: number; // секунды
}
