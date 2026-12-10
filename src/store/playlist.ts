import { uuidV4 } from "@/lib/uuid";
import { create } from "zustand";
import type { Entry, TrackId } from "@/types";

interface PlaylistState {
  entries: Entry[];
  highlighted: TrackId | null;
  add: (ids: TrackId[], index?: number) => void;
  remove: (entryId: string) => void;
  move: (entryId: string, index: number) => void;
}
export const usePlaylistStore = create<PlaylistState>()((set) => ({
  entries: [], highlighted: null,
  add: (ids, index) => set((s) => {
    const existing = new Set(s.entries.map((e) => e.trackId));
    const added: Entry[] = [];
    let duplicate: string | null = null;
    for (const id of ids) {
      if (existing.has(id)) { duplicate = id; continue; }
      existing.add(id); added.push({ entryId: uuidV4(), trackId: id });
    }
    if (duplicate) {
      const highlighted = duplicate;
      setTimeout(() => set((state) => state.highlighted === highlighted ? { highlighted: null } : state), 1800);
    }
    const entries = [...s.entries]; entries.splice(index ?? entries.length, 0, ...added);
    return { entries, highlighted: duplicate };
  }),
  remove: (id) => set((s) => ({ entries: s.entries.filter((e) => e.entryId !== id) })),
  move: (id, index) => set((s) => {
    const from = s.entries.findIndex((e) => e.entryId === id);
    if (from < 0) return s;
    const entries = [...s.entries]; const [entry] = entries.splice(from, 1);
    if (entry) entries.splice(Math.max(0, index - (from < index ? 1 : 0)), 0, entry);
    return { entries };
  }),
}));
