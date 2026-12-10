import { create } from "zustand";
import { commands, events } from "@/ipc";
import type { LibraryChangedEvent, LibraryMetaEvent, LibraryScan } from "@/ipc";
import { useTracksStore } from "@/store/tracks";
import type { FolderNode, Track } from "@/types";

export type LibraryStatus = "idle" | "scanning" | "ready" | "error";

export interface LibraryState {
  root: string | null;
  scanId: number | null;
  tree: FolderNode | null;
  status: LibraryStatus;
  error: string | null;
  /** Пути раскрытых папок (§9.1 `ui.expandedFolders`). */
  expandedFolders: string[];
  toggleFolder: (path: string) => void;
  setExpanded: (path: string, v: boolean) => void;
  /** LIB-01/06: диалог выбора папки, затем сканирование. Отмена диалога ничего не меняет. */
  chooseRoot: () => Promise<void>;
  /** LIB-06: повторное сканирование текущего корня. */
  rescan: () => Promise<void>;
  applyScan: (scan: LibraryScan) => void;
  applyMeta: (evt: LibraryMetaEvent) => void;
  applyChanged: (evt: LibraryChangedEvent) => void;
  /** Подписка на события библиотеки; возвращает функцию отписки. */
  init: () => () => void;
}

/** Текст ошибки для пользователя: `AppError.message` либо запасной вариант. */
export function errorMessage(e: unknown): string {
  if (typeof e === "object" && e !== null && "message" in e && typeof e.message === "string" && e.message) {
    return e.message;
  }
  if (typeof e === "string" && e) return e;
  return "Не удалось выполнить операцию";
}

export function withExpanded(list: readonly string[], path: string, value?: boolean): string[] {
  const has = list.includes(path);
  const want = value ?? !has;
  if (want === has) return list as string[];
  return want ? [...list, path] : list.filter((p) => p !== path);
}

/**
 * Треки из результата сканирования (без тегов). Если запись уже есть и файл не менялся
 * (size и mtime), оставляем её с загруженными тегами.
 */
export function newTracksFromScan(existing: Readonly<Record<string, Track>>, scanned: readonly Track[]): Track[] {
  return scanned.filter((t) => {
    const old = existing[t.id];
    return !old || old.size !== t.size || old.mtime !== t.mtime;
  });
}

// Порядковый номер последнего запроса сканирования: устаревший ответ игнорируется.
let scanSeq = 0;

export const useLibraryStore = create<LibraryState>()((set, get) => {
  const runScan = async (root: string): Promise<void> => {
    const seq = ++scanSeq;
    set((s) => ({
      root,
      status: "scanning",
      error: null,
      // смена корня: дерево и раскрытие сбрасываются; пересканирование показывает старое дерево
      ...(s.root === root ? {} : { tree: null, scanId: null, expandedFolders: [] }),
    }));
    try {
      const scan = await commands.scanLibrary(root);
      if (seq !== scanSeq) return;
      get().applyScan(scan);
    } catch (e) {
      if (seq !== scanSeq) return;
      set({ status: "error", error: errorMessage(e) });
    }
  };

  return {
    root: null,
    scanId: null,
    tree: null,
    status: "idle",
    error: null,
    expandedFolders: [],
    toggleFolder: (path) => set((s) => ({ expandedFolders: withExpanded(s.expandedFolders, path) })),
    setExpanded: (path, v) => set((s) => ({ expandedFolders: withExpanded(s.expandedFolders, path, v) })),
    chooseRoot: async () => {
      let picked: string | null;
      try {
        picked = await commands.pickLibraryRoot();
      } catch (e) {
        set({ status: "error", error: errorMessage(e) });
        return;
      }
      if (picked === null) return;
      await runScan(picked);
    },
    rescan: async () => {
      const { root } = get();
      if (root === null) return;
      await runScan(root);
    },
    applyScan: (scan) => {
      const fresh = newTracksFromScan(useTracksStore.getState().tracks, scan.tracks);
      useTracksStore.getState().upsertTracks(fresh);
      set((s) => ({
        root: scan.root,
        scanId: scan.scanId,
        tree: scan.tree,
        status: "ready",
        error: null,
        expandedFolders: s.root === scan.root || s.root === null ? s.expandedFolders : [],
      }));
    },
    applyMeta: (evt) => {
      if (evt.scanId !== get().scanId) return;
      useTracksStore.getState().upsertTracks(evt.tracks);
    },
    applyChanged: (evt) => {
      if (evt.scanId !== get().scanId) return;
      // Удалённые треки из реестра не убираем: на них могут ссылаться плейлист и сет (этап 6).
      useTracksStore.getState().upsertTracks(evt.added);
      set({ tree: evt.tree });
    },
    init: () => {
      let disposed = false;
      const unlisteners: Array<() => void> = [];
      const subscribe = (p: Promise<() => void>) => {
        p.then((un) => {
          if (disposed) un();
          else unlisteners.push(un);
        }).catch((e: unknown) => {
          console.error("Не удалось подписаться на события библиотеки", e);
        });
      };
      subscribe(events.libraryMeta.listen((e) => get().applyMeta(e.payload)));
      subscribe(events.libraryChanged.listen((e) => get().applyChanged(e.payload)));
      return () => {
        disposed = true;
        for (const un of unlisteners.splice(0)) un();
      };
    },
  };
});
