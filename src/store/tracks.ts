import { create } from "zustand";
import type { Track, TrackId } from "@/types";

/** Окно объединения входящих пачек (NFR-01): стор обновляется не чаще раза за этот интервал. */
export const FLUSH_INTERVAL_MS = 100;

function sameFields(a: Track, b: Track): boolean {
  const keys = Object.keys(b) as Array<keyof Track>;
  return keys.every((k) => Object.is(a[k], b[k]));
}

/**
 * Добавляет/обновляет треки: поля существующей записи перезаписываются. Неизменённые записи
 * сохраняют ссылку; если ничего не изменилось, возвращается тот же объект.
 */
export function mergeTracks(current: Record<TrackId, Track>, incoming: readonly Track[]): Record<TrackId, Track> {
  let next: Record<TrackId, Track> | null = null;
  for (const t of incoming) {
    const old = (next ?? current)[t.id];
    if (old && sameFields(old, t)) continue;
    next ??= { ...current };
    next[t.id] = old ? { ...old, ...t } : t;
  }
  return next ?? current;
}

/** Подставляет длительности в существующие записи; без изменений возвращает тот же объект. */
export function applyDurations(
  current: Record<TrackId, Track>,
  durations: Readonly<Record<TrackId, number>>,
): Record<TrackId, Track> {
  let next: Record<TrackId, Track> | null = null;
  for (const [id, duration] of Object.entries(durations)) {
    const old = (next ?? current)[id];
    if (!old || old.duration === duration) continue;
    next ??= { ...current };
    next[id] = { ...old, duration };
  }
  return next ?? current;
}

/**
 * Удаляет из реестра треки библиотеки, которых нет в `keepIds` и на которые никто не ссылается.
 * Если удалять нечего, возвращает тот же объект.
 */
export function pruneLibraryTracks(
  registry: Record<TrackId, Track>,
  keepIds: ReadonlySet<string>,
  isReferenced: (id: TrackId) => boolean,
): Record<TrackId, Track> {
  let next: Record<TrackId, Track> | null = null;
  for (const [id, t] of Object.entries(registry)) {
    if (t.source !== "library" || keepIds.has(id) || isReferenced(id)) continue;
    next ??= { ...registry };
    delete next[id];
  }
  return next ?? registry;
}

export interface TracksState {
  /** Общий реестр треков: библиотека, плейлист и сет ссылаются на него по `TrackId`. */
  tracks: Record<TrackId, Track>;
  /** Ставит треки в очередь; в реестр они попадают одним `set` не чаще раза за `FLUSH_INTERVAL_MS`. */
  upsertTracks: (tracks: readonly Track[]) => void;
  /**
   * Точные длительности из декодера (`peaks:ready`, §8.3): заменяют теговые. Применяются в той же
   * очереди, что и `upsertTracks`; запоминаются, поэтому позднее пришедшие теги их не затрут.
   */
  setDurations: (durations: Readonly<Record<TrackId, number>>) => void;
  /** Файл трека изменился: забыть запомненную точную длительность (пики устарели). */
  forgetExact: (ids: readonly TrackId[]) => void;
  /** Немедленно применяет очередь (тесты, `applyScan`). */
  flushTracks: () => void;
  /** Чистка реестра от треков библиотеки без ссылок (применяет очередь перед чисткой). */
  pruneLibrary: (keepIds: ReadonlySet<string>, isReferenced: (id: TrackId) => boolean) => void;
  getTrack: (id: TrackId) => Track | undefined;
}

export const useTracksStore = create<TracksState>()((set, get) => {
  let queue: Track[] = [];
  let durationQueue: Record<TrackId, number> = {};
  /** Точные длительности, которые должны пережить обновление тегов. */
  const exact: Record<TrackId, number> = {};
  let timer: ReturnType<typeof setTimeout> | null = null;

  const flush = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    const durations = durationQueue;
    if (queue.length === 0 && Object.keys(durations).length === 0) return;
    const batch = queue.map((t) => (t.id in exact ? { ...t, duration: exact[t.id] ?? null } : t));
    queue = [];
    durationQueue = {};
    set((s) => {
      const tracks = applyDurations(mergeTracks(s.tracks, batch), durations);
      return tracks === s.tracks ? s : { tracks };
    });
  };

  return {
    tracks: {},
    upsertTracks: (tracks) => {
      if (tracks.length === 0) return;
      for (const t of tracks) queue.push(t);
      timer ??= setTimeout(flush, FLUSH_INTERVAL_MS);
    },
    setDurations: (durations) => {
      const entries = Object.entries(durations);
      if (entries.length === 0) return;
      for (const [id, d] of entries) {
        durationQueue[id] = d;
        exact[id] = d;
      }
      timer ??= setTimeout(flush, FLUSH_INTERVAL_MS);
    },
    forgetExact: (ids) => {
      for (const id of ids) {
        delete exact[id];
        delete durationQueue[id];
      }
    },
    flushTracks: flush,
    pruneLibrary: (keepIds, isReferenced) => {
      flush();
      set((s) => {
        const tracks = pruneLibraryTracks(s.tracks, keepIds, isReferenced);
        return tracks === s.tracks ? s : { tracks };
      });
    },
    getTrack: (id) => get().tracks[id],
  };
});
