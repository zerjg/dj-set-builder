import type { StateSnapshot } from "react-virtuoso";
import { create } from "zustand";
import { commands, events } from "@/ipc";
import type { LibraryChangedEvent, LibraryMetaEvent, LibraryScan } from "@/ipc";
import { collectFileIds } from "@/lib/tree";
import { useTracksStore } from "@/store/tracks";
import type { FolderNode, Track } from "@/types";

export type LibraryStatus = "idle" | "scanning" | "ready" | "error";

export interface LibraryInit {
  /**
   * Резолвится, когда обе подписки `listen` установлены. Отклоняется, если подписаться не удалось
   * (статус/ошибка уже записаны в стор). Для отменённого (`dispose`) init резолвится.
   */
  ready: Promise<void>;
  /** Идемпотентно снимает подписки (в том числе после позднего резолва `listen`). */
  dispose: () => void;
}

export interface LibraryState {
  root: string | null;
  /** `scanId` применённого дерева. */
  scanId: number | null;
  tree: FolderNode | null;
  /** `error` — только когда библиотеки нет; сбои при уже загруженной библиотеке — плашка (`error` при другом статусе). */
  status: LibraryStatus;
  error: string | null;
  /** LIB-05: `false` — корень недоступен, дерево остаётся приглушённым. */
  rootAvailable: boolean;
  /** Открыт диалог выбора папки или идёт сканирование: повторный вход блокируется (LIB-06). */
  picking: boolean;
  /** D-18: последний выданный `scanId` (монотонный счётчик). */
  lastScanId: number;
  /** D-18: `scanId` запроса, ответа на который ещё нет. */
  pendingScanId: number | null;
  /** D-18: последнее `library:changed` для `pendingScanId`, применяется после `applyScan`. */
  pendingChanged: LibraryChangedEvent | null;
  /** Состояние списка Virtuoso на время сворачивания панели (UI, не сериализуется). */
  listState: StateSnapshot | null;
  /** Пути раскрытых папок (§9.1 `ui.expandedFolders`). */
  expandedFolders: string[];
  toggleFolder: (path: string) => void;
  setExpanded: (path: string, v: boolean) => void;
  setListState: (s: StateSnapshot | null) => void;
  /** LIB-01/06: диалог выбора папки, затем сканирование. Отмена диалога ничего не меняет. */
  chooseRoot: () => Promise<void>;
  /** LIB-06: повторное сканирование текущего корня. */
  rescan: () => Promise<void>;
  applyScan: (scan: LibraryScan) => void;
  applyMeta: (evt: LibraryMetaEvent) => void;
  applyChanged: (evt: LibraryChangedEvent) => void;
  /** Подписка на события библиотеки. Повторный вызов при активной подписке возвращает ту же. */
  init: () => LibraryInit;
}

/** Текст ошибки для пользователя: `AppError.message` либо запасной вариант. */
export function errorMessage(e: unknown): string {
  if (typeof e === "object" && e !== null && "message" in e && typeof e.message === "string" && e.message) {
    return e.message;
  }
  if (typeof e === "string" && e) return e;
  return "Не удалось выполнить операцию";
}

function isSuperseded(e: unknown): boolean {
  return typeof e === "object" && e !== null && "code" in e && e.code === "superseded";
}

export const SUBSCRIBE_ERROR = "Не удалось подписаться на обновления библиотеки";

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

// Активная подписка (одна на приложение): защита от двойной подписки при StrictMode.
let activeInit: LibraryInit | null = null;

export const useLibraryStore = create<LibraryState>()((set, get) => {
  const pruneRegistry = (tree: FolderNode) => {
    // TODO этап 4: плейлист и сет
    useTracksStore.getState().pruneLibrary(collectFileIds(tree), () => false);
  };

  const applyChangedNow = (evt: LibraryChangedEvent) => {
    const tracks = useTracksStore.getState();
    if (evt.rootAvailable) tracks.upsertTracks(evt.added);
    set({ tree: evt.tree, rootAvailable: evt.rootAvailable });
    // При недоступном корне дерево — последнее известное: реестр не чистим.
    if (evt.rootAvailable) pruneRegistry(evt.tree);
  };

  /** Ошибка операции: без библиотеки — экран ошибки, с библиотекой — плашка поверх неё. */
  const fail = (e: unknown) => {
    set((s) => ({ status: s.tree === null ? "error" : "ready", error: errorMessage(e) }));
  };

  const runScan = async (root: string): Promise<void> => {
    const scanId = get().lastScanId + 1;
    // Корень, дерево и раскрытие не трогаем до ответа: при ошибке текущая библиотека остаётся.
    set({ lastScanId: scanId, pendingScanId: scanId, pendingChanged: null, status: "scanning", error: null });
    let scan: LibraryScan;
    try {
      scan = await commands.scanLibrary(root, scanId);
    } catch (e) {
      if (scanId < get().lastScanId || isSuperseded(e)) return;
      set({ pendingScanId: null, pendingChanged: null });
      fail(e);
      return;
    }
    if (scanId < get().lastScanId) return;
    get().applyScan(scan);
    const changed = get().pendingChanged;
    set({ pendingScanId: null, pendingChanged: null });
    if (changed !== null && changed.scanId === scan.scanId) applyChangedNow(changed);
  };

  /** Блокирует повторный вход, пока открыт диалог или идёт сканирование; ждёт подписок. */
  const exclusive = async (body: () => Promise<void>): Promise<void> => {
    if (get().picking) return;
    set({ picking: true });
    try {
      if (activeInit) await activeInit.ready;
      await body();
    } catch (e) {
      // Отказ подписки уже записан в стор, остальное — в консоль.
      if (get().error !== SUBSCRIBE_ERROR) console.error(e);
    } finally {
      set({ picking: false });
    }
  };

  return {
    root: null,
    scanId: null,
    tree: null,
    status: "idle",
    error: null,
    rootAvailable: true,
    picking: false,
    lastScanId: 0,
    pendingScanId: null,
    pendingChanged: null,
    listState: null,
    expandedFolders: [],
    toggleFolder: (path) => set((s) => ({ expandedFolders: withExpanded(s.expandedFolders, path) })),
    setExpanded: (path, v) => set((s) => ({ expandedFolders: withExpanded(s.expandedFolders, path, v) })),
    setListState: (listState) => set({ listState }),
    chooseRoot: () =>
      exclusive(async () => {
        let picked: string | null;
        try {
          picked = await commands.pickLibraryRoot();
        } catch (e) {
          // Сбой самого диалога не ломает библиотеку: только плашка.
          set({ error: errorMessage(e) });
          return;
        }
        if (picked === null) return;
        await runScan(picked);
      }),
    rescan: () =>
      exclusive(async () => {
        const { root } = get();
        if (root === null) return;
        await runScan(root);
      }),
    applyScan: (scan) => {
      const tracks = useTracksStore.getState();
      tracks.flushTracks();
      tracks.upsertTracks(newTracksFromScan(useTracksStore.getState().tracks, scan.tracks));
      tracks.flushTracks();
      set((s) => {
        const rootChanged = s.root !== null && s.root !== scan.root;
        return {
          root: scan.root,
          scanId: scan.scanId,
          tree: scan.tree,
          status: "ready",
          error: null,
          rootAvailable: true,
          // LIB-07: смена корня сбрасывает раскрытие; при `root === null` (первый выбор, восстановление
          // сессии) раскрытие сохраняется. `root` выставляется только здесь, поэтому сравнение честное.
          ...(rootChanged ? { expandedFolders: [], listState: null } : {}),
        };
      });
      pruneRegistry(scan.tree);
    },
    applyMeta: (evt) => {
      const { scanId, pendingScanId } = get();
      if (evt.scanId !== scanId && evt.scanId !== pendingScanId) return;
      useTracksStore.getState().upsertTracks(evt.tracks);
    },
    applyChanged: (evt) => {
      const { scanId, pendingScanId } = get();
      if (evt.scanId === pendingScanId) set({ pendingChanged: evt });
      else if (evt.scanId === scanId) applyChangedNow(evt);
    },
    init: () => {
      if (activeInit) return activeInit;
      let disposed = false;
      const unlisteners: Array<() => void> = [];
      const subscribe = (p: Promise<() => void>): Promise<void> =>
        p.then((un) => {
          if (disposed) un();
          else unlisteners.push(un);
        });
      const dispose = () => {
        disposed = true;
        if (activeInit === handle) activeInit = null;
        for (const un of unlisteners.splice(0)) un();
      };
      const ready = Promise.all([
        subscribe(events.libraryMeta.listen((e) => get().applyMeta(e.payload))),
        subscribe(events.libraryChanged.listen((e) => get().applyChanged(e.payload))),
      ]).then(
        () => undefined,
        (e: unknown) => {
          console.error(SUBSCRIBE_ERROR, e);
          const wasDisposed = disposed;
          dispose();
          if (wasDisposed) return;
          fail({ message: SUBSCRIBE_ERROR });
          throw e;
        },
      );
      const handle: LibraryInit = { ready, dispose };
      activeInit = handle;
      return handle;
    },
  };
});
