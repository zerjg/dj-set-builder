import { create } from "zustand";
import type { Track, TrackId } from "@/types";

/** Добавляет/обновляет треки: поля существующей записи перезаписываются, запись сохраняется. */
export function mergeTracks(current: Record<TrackId, Track>, incoming: readonly Track[]): Record<TrackId, Track> {
  if (incoming.length === 0) return current;
  const next = { ...current };
  for (const t of incoming) {
    const old = next[t.id];
    next[t.id] = old ? { ...old, ...t } : t;
  }
  return next;
}

export interface TracksState {
  /** Общий реестр треков: библиотека, плейлист и сет ссылаются на него по `TrackId`. */
  tracks: Record<TrackId, Track>;
  upsertTracks: (tracks: readonly Track[]) => void;
  getTrack: (id: TrackId) => Track | undefined;
}

export const useTracksStore = create<TracksState>()((set, get) => ({
  tracks: {},
  upsertTracks: (tracks) => set((s) => ({ tracks: mergeTracks(s.tracks, tracks) })),
  getTrack: (id) => get().tracks[id],
}));
