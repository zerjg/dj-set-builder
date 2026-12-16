import { commands } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { trackDisplayName } from "@/lib/trackDisplay";
import { chooseRelinkCandidate, type RelinkCandidate } from "@/store/dialogs";
import { useLibraryStore } from "@/store/library";
import { usePlaylistStore } from "@/store/playlist";
import { useSetStore } from "@/store/set";
import { pushToast } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import type { Entry, Track, TrackId } from "@/types";

/** Имя файла без папок; сравнение без учёта регистра и формы Unicode (NFC/NFD, D-17). */
export function fileNameKey(path: string): string {
  return (path.split(/[\\/]/).pop() ?? path).normalize("NFC").toLowerCase();
}

/**
 * SES-08 «Найти в библиотеке»: треки текущей библиотеки с тем же именем файла и размером.
 * Если таких нет — с тем же именем и другим размером (файл перетегировали или перекодировали).
 */
export function findCandidates(missing: Track | undefined, id: TrackId, registry: Record<TrackId, Track>): RelinkCandidate[] {
  const key = fileNameKey(id);
  const sameName = Object.values(registry).filter((t) => t.source === "library" && t.id !== id && t.status !== "missing" && fileNameKey(t.id) === key);
  const sameSize = missing ? sameName.filter((t) => t.size === missing.size) : [];
  const list = sameSize.length > 0 ? sameSize.map((t) => ({ path: t.id, sameSize: true })) : sameName.map((t) => ({ path: t.id, sameSize: false }));
  return list.sort((a, b) => a.path.localeCompare(b.path));
}

/** Заменить трек во всех записях; повтор в плейлисте (PL-05) убирается, остаётся первая запись. */
export function replaceTrackInEntries(oldId: TrackId, newId: TrackId): void {
  const swap = (e: Entry) => (e.trackId === oldId ? { ...e, trackId: newId } : e);
  usePlaylistStore.setState((s) => {
    if (!s.entries.some((e) => e.trackId === oldId)) return s;
    const seen = new Set<TrackId>();
    const entries = s.entries.map(swap).filter((e) => {
      if (seen.has(e.trackId)) return false;
      seen.add(e.trackId);
      return true;
    });
    return { entries };
  });
  useSetStore.setState((s) => ({
    sections: s.sections.map((x) => (x.entries.some((e) => e.trackId === oldId) ? { ...x, entries: x.entries.map(swap) } : x)),
  }));
}

/** SES-08: привязать пропавший трек к файлу `newPath`; путь меняется во всех записях. */
export async function relinkTrack(oldId: TrackId, newPath: string): Promise<boolean> {
  let track: Track | undefined;
  try {
    const { tracks } = await commands.expandPaths([newPath]);
    track = tracks[0];
  } catch (error) {
    pushToast({ kind: "error", message: errorMessage(error, "Не удалось прочитать файл") });
    return false;
  }
  if (!track) {
    pushToast({ kind: "error", message: "Файл не найден или его формат не поддерживается" });
    return false;
  }
  const store = useTracksStore.getState();
  store.flushTracks();
  const known = useTracksStore.getState().tracks[track.id];
  // Трек библиотеки сохраняет свою запись реестра (источник, теги); статус — по факту.
  store.upsertTracks([known ? { ...known, status: "ok" } : track]);
  store.flushTracks();
  if (track.id !== oldId) replaceTrackInEntries(oldId, track.id);
  pushToast({ message: `Файл привязан: ${trackDisplayName(useTracksStore.getState().tracks[track.id], track.id)}` });
  return true;
}

/** SES-08 «Указать файл…». */
export async function pickFileFor(id: TrackId): Promise<void> {
  let path: string | null;
  try {
    path = await commands.pickAudioFile(id);
  } catch (error) {
    pushToast({ kind: "error", message: errorMessage(error, "Не удалось открыть выбор файла") });
    return;
  }
  if (path !== null) await relinkTrack(id, path);
}

/** SES-08 «Найти в библиотеке». */
export async function findInLibrary(id: TrackId): Promise<void> {
  if (useLibraryStore.getState().root === null) {
    pushToast({ message: "Библиотека не выбрана: выберите папку с музыкой" });
    return;
  }
  useTracksStore.getState().flushTracks();
  const registry = useTracksStore.getState().tracks;
  const missing = registry[id];
  const name = trackDisplayName(missing, id);
  const candidates = findCandidates(missing, id, registry);
  if (candidates.length === 0) {
    pushToast({ message: `В библиотеке не найден файл «${id.split(/[\\/]/).pop() ?? id}»` });
    return;
  }
  const chosen = await chooseRelinkCandidate({ trackId: id, name, candidates });
  if (chosen !== null) await relinkTrack(id, chosen);
}
