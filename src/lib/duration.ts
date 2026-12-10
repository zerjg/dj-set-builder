import type { Entry, Section, Track, TrackId } from "@/types";

/** Сумма длительностей записей; неизвестная длительность (или неизвестный трек) = 0. */
export function entriesDuration(entries: readonly Entry[], tracks: Record<TrackId, Track>): number {
  return entries.reduce((sum, e) => sum + (tracks[e.trackId]?.duration ?? 0), 0);
}

/** Общая длительность сета в секундах. */
export function setTotalDuration(sections: readonly Section[], tracks: Record<TrackId, Track>): number {
  return sections.reduce((sum, s) => sum + entriesDuration(s.entries, tracks), 0);
}
