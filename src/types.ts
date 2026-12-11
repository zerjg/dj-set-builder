// Track и FolderNode описаны в Rust (D-17) и приходят через @/ipc.
export type { Track, FolderNode } from "@/ipc";

export type TrackId = string; // нормализованный абсолютный путь
export type EntryId = string; // uuid
/** Идентификаторы секций (SPEC §7). */
export type SectionId = "welcome" | "opening" | "warmUp" | "buildUp" | "peak" | "descent" | "grounding";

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

export interface PlayerState {
  // не сохраняется
  trackId?: TrackId;
  playing: boolean;
  position: number; // секунды
}
