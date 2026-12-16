import { historyReferences } from "@/store/history";
import { usePlaylistStore } from "@/store/playlist";
import { useSetStore } from "@/store/set";
import { create } from "zustand";
import { commands, events } from "@/ipc";
import type { LibraryChangedEvent, LibraryMetaEvent, LibraryScan } from "@/ipc";
import type { ListSnapshot } from "@/lib/listSnapshot";
import { invalidate, requestBackground } from "@/lib/peaksService";
import { collectFileIds, collectFileIdsInOrder, pruneExpanded } from "@/lib/tree";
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
  /** Ошибка `error` возникла при недоступном корне (её снимает восстановление корня). */
  errorWhileUnavailable: boolean;
  /** Открыт диалог выбора папки или идёт сканирование: повторный вход блокируется (LIB-06). */
  picking: boolean;
  /** D-18: последний выданный `scanId` (монотонный счётчик). */
  lastScanId: number;
  /** D-18: `scanId` запроса, ответа на который ещё нет. */
  pendingScanId: number | null;
  /** D-18: все `library:changed` для `pendingScanId` по порядку прихода; применяются после `applyScan`. */
  pendingChanged: LibraryChangedEvent[];
  /** Состояние списка Virtuoso на время сворачивания панели (UI, не сериализуется). */
  listState: ListSnapshot | null;
  /** Пути раскрытых папок (§9.1 `ui.expandedFolders`). */
  expandedFolders: string[];
  toggleFolder: (path: string) => void;
  setExpanded: (path: string, v: boolean) => void;
  setListState: (s: ListSnapshot | null) => void;
  /** LIB-01/06: диалог выбора папки, затем сканирование. Отмена диалога ничего не меняет. */
  chooseRoot: () => Promise<void>;
  /** LIB-06: повторное сканирование текущего корня. */
  rescan: () => Promise<void>;
  /** SES-07: открыть корень из загруженной сессии с её раскрытыми папками. */
  openRoot: (root: string, expandedFolders: string[]) => Promise<void>;
  /** Скрыть плашку ошибки (при уже загруженной библиотеке или после сбоя диалога). */
  dismissError: () => void;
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
export const SCAN_START_ERROR = "Не удалось начать сканирование, повторите";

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
    useTracksStore.getState().pruneLibrary(collectFileIds(tree), (id) => usePlaylistStore.getState().entries.some((e) => e.trackId === id) || useSetStore.getState().sections.some((section) => section.entries.some((e) => e.trackId === id)) || historyReferences(id));
  };

  /** LIB-04, NFR-02: фоновый расчёт пиков для всех треков дерева в порядке дерева. */
  const requestPeaksFor = (tree: FolderNode) => requestBackground(collectFileIdsInOrder(tree));

  const applyChangedNow = (evt: LibraryChangedEvent, prune = true) => {
    const tracks = useTracksStore.getState();
    if (evt.rootAvailable) {
      // Сначала очередь (в т.ч. теги из `meta`), чтобы `added` не затёр уже загруженные теги.
      tracks.flushTracks();
      const fresh = newTracksFromScan(useTracksStore.getState().tracks, evt.added);
      invalidate(fresh.map((t) => t.id));
      tracks.upsertTracks(fresh);
      const existing = useTracksStore.getState().tracks;
      tracks.upsertTracks(evt.added.flatMap((t) => (() => { const old = existing[t.id]; return old?.status === "missing" && !fresh.some((f) => f.id === t.id) ? [{ ...old, status: "ok" as const }] : []; })()));
      tracks.upsertTracks(evt.removed.flatMap((id) => existing[id] ? [{ ...existing[id], status: "missing" as const }] : []));
    }
    set((s) => {
      // Ошибку снимает только восстановление корня (false → true) и только связанная с недоступностью.
      const restored = evt.rootAvailable && !s.rootAvailable;
      const clear = restored && s.errorWhileUnavailable && s.error !== SUBSCRIBE_ERROR;
      return {
        tree: evt.tree,
        rootAvailable: evt.rootAvailable,
        ...(evt.rootAvailable ? { expandedFolders: pruneExpanded(s.expandedFolders, evt.tree) } : {}),
        ...(clear ? { error: null, errorWhileUnavailable: false } : {}),
      };
    });
    // При недоступном корне дерево — последнее известное: реестр не чистим.
    if (evt.rootAvailable && prune) {
      pruneRegistry(evt.tree);
      if (evt.added.length > 0) requestPeaksFor(evt.tree);
    }
  };

  /** Применяет ответ сканирования без чистки реестра (её делает вызывающий). */
  const applyScanNow = (scan: LibraryScan) => {
    const tracks = useTracksStore.getState();
    tracks.flushTracks();
    const fresh = newTracksFromScan(useTracksStore.getState().tracks, scan.tracks);
    invalidate(fresh.map((t) => t.id));
    tracks.upsertTracks(fresh);
    const existing = useTracksStore.getState().tracks;
    tracks.upsertTracks(scan.tracks.flatMap((t) => (() => { const old = existing[t.id]; return old?.status === "missing" && !fresh.some((f) => f.id === t.id) ? [{ ...old, status: "ok" as const }] : []; })()));
    tracks.flushTracks();
    set((s) => {
      const rootChanged = s.root !== null && s.root !== scan.root;
      return {
        root: scan.root,
        scanId: scan.scanId,
        tree: scan.tree,
        status: "ready",
        error: null,
        errorWhileUnavailable: false,
        rootAvailable: true,
        // LIB-07: смена корня сбрасывает раскрытие и снимок списка; при `root === null` (первый выбор,
        // восстановление сессии) заранее заданное раскрытие сохраняется, но обрезается по дереву.
        // `root` выставляется только здесь, поэтому сравнение честное.
        expandedFolders: rootChanged ? [] : pruneExpanded(s.expandedFolders, scan.tree),
        ...(rootChanged ? { listState: null } : {}),
      };
    });
  };

  /** Ошибка операции: без библиотеки — экран ошибки, с библиотекой — плашка поверх неё. */
  const fail = (e: unknown) => {
    set((s) => ({
      status: s.tree === null ? "error" : "ready",
      error: errorMessage(e),
      errorWhileUnavailable: !s.rootAvailable,
    }));
  };

  /** `expanded` — раскрытые папки, которые нужно применить после сканирования (импорт сессии). */
  const runScan = async (root: string, expanded?: string[]): Promise<void> => {
    const scanId = get().lastScanId + 1;
    // Корень, дерево и раскрытие не трогаем до ответа: при ошибке текущая библиотека остаётся.
    set({ lastScanId: scanId, pendingScanId: scanId, pendingChanged: [], status: "scanning", error: null, errorWhileUnavailable: false });
    let scan: LibraryScan;
    try {
      scan = await commands.scanLibrary(root, scanId);
    } catch (e) {
      // Ответ на запрос, обогнанный более новым запросом UI, игнорируем.
      if (scanId < get().lastScanId) return;
      set({ pendingScanId: null, pendingChanged: [] });
      // `superseded` для последнего запроса — сбой: «Сканирование…» не должно остаться.
      if (isSuperseded(e)) {
        set((s) => ({
          status: s.tree === null ? "idle" : "ready",
          picking: false,
          error: SCAN_START_ERROR,
          errorWhileUnavailable: false,
        }));
      } else {
        fail(e);
      }
      return;
    }
    if (scanId < get().lastScanId) return;
    const deferred = get().pendingChanged.filter((c) => c.scanId === scan.scanId);
    set({ pendingScanId: null, pendingChanged: [] });
    applyScanNow(scan);
    if (expanded !== undefined) set({ expandedFolders: pruneExpanded(expanded, scan.tree), listState: null });
    let keepTree = scan.tree;
    for (const evt of deferred) {
      applyChangedNow(evt, false);
      if (evt.rootAvailable) keepTree = evt.tree;
    }
    // Чистим реестр один раз, по дереву после всех отложенных событий.
    pruneRegistry(keepTree);
    requestPeaksFor(keepTree);
  };

  /** Блокирует повторный вход, пока открыт диалог или идёт сканирование; ждёт подписок. */
  const exclusive = async (body: () => Promise<void>): Promise<void> => {
    if (get().picking) return;
    set({ picking: true });
    try {
      // Каждое действие пользователя повторяет подписку, если прошлая не удалась.
      await (activeInit ?? get().init()).ready;
      // Подписка восстановлена: ошибка отказа подписки (без библиотеки) больше не актуальна.
      set((s) => (s.error === SUBSCRIBE_ERROR ? { error: null, errorWhileUnavailable: false, status: s.tree === null ? "idle" : s.status } : {}));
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
    errorWhileUnavailable: false,
    picking: false,
    lastScanId: 0,
    pendingScanId: null,
    pendingChanged: [],
    listState: null,
    expandedFolders: [],
    toggleFolder: (path) => set((s) => ({ expandedFolders: withExpanded(s.expandedFolders, path) })),
    setExpanded: (path, v) => set((s) => ({ expandedFolders: withExpanded(s.expandedFolders, path, v) })),
    setListState: (listState) => set({ listState }),
    dismissError: () => set((s) => (s.status === "error" ? {} : { error: null, errorWhileUnavailable: false })),
    chooseRoot: () =>
      exclusive(async () => {
        let picked: string | null;
        try {
          picked = await commands.pickLibraryRoot();
        } catch (e) {
          // Сбой самого диалога не ломает библиотеку: только плашка.
          set({ error: errorMessage(e), errorWhileUnavailable: false });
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
    openRoot: (root, expandedFolders) =>
      exclusive(async () => {
        await runScan(root, expandedFolders);
      }),
    applyScan: (scan) => {
      applyScanNow(scan);
      pruneRegistry(scan.tree);
      requestPeaksFor(scan.tree);
    },
    applyMeta: (evt) => {
      const { scanId, pendingScanId } = get();
      if (evt.scanId !== scanId && evt.scanId !== pendingScanId) return;
      const known = useTracksStore.getState().tracks;
      // Файл изменён на месте (size/mtime другие): пики и точная длительность устарели.
      invalidate(evt.tracks.filter((t) => known[t.id] && (known[t.id]?.size !== t.size || known[t.id]?.mtime !== t.mtime)).map((t) => t.id));
      useTracksStore.getState().upsertTracks(evt.tracks);
    },
    applyChanged: (evt) => {
      const { scanId, pendingScanId } = get();
      if (evt.scanId === pendingScanId) set((s) => ({ pendingChanged: [...s.pendingChanged, evt] }));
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
