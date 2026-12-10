import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FolderNode, LibraryChangedEvent, LibraryScan } from "@/ipc";
import { commands } from "@/ipc";
import { makeTrack } from "@/test/factories";
import { events } from "@/ipc";
import * as peaksService from "@/lib/peaksService";
import { SCAN_START_ERROR, SUBSCRIBE_ERROR, useLibraryStore } from "./library";
import { useTracksStore } from "./tracks";

vi.mock("@/ipc", () => ({
  commands: { pickLibraryRoot: vi.fn(), scanLibrary: vi.fn() },
  events: {
    libraryMeta: { listen: vi.fn() },
    libraryChanged: { listen: vi.fn() },
  },
}));

const pick = vi.mocked(commands.pickLibraryRoot);
const scanFn = vi.mocked(commands.scanLibrary);
const listenMeta = vi.mocked(events.libraryMeta.listen);
const listenChanged = vi.mocked(events.libraryChanged.listen);

const tree = (root: string, files: string[] = []): FolderNode => ({
  name: "root",
  path: root,
  folders: [{ name: "sub", path: `${root}/sub`, folders: [], files }],
  files: [],
});
const scan = (root: string, scanId = 1, ids: string[] = [`${root}/sub/a.mp3`]): LibraryScan => ({
  scanId,
  root,
  tree: tree(root, ids),
  tracks: ids.map((id) => makeTrack(id)),
});

const deferred = <T>() => {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
};

const defaultListen = () => {
  listenMeta.mockResolvedValue(vi.fn());
  listenChanged.mockResolvedValue(vi.fn());
};

beforeEach(() => {
  // Снимаем подписку, оставшуюся от прошлого теста (activeInit — модульное состояние).
  defaultListen();
  useLibraryStore.getState().init().dispose();
  vi.clearAllMocks();
  defaultListen();
  useLibraryStore.setState({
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
  });
  useTracksStore.getState().flushTracks();
  useTracksStore.setState({ tracks: {} });
});

const flush = () => useTracksStore.getState().flushTracks();
const changed = (scanId: number, t: FolderNode, extra: Partial<LibraryChangedEvent> = {}): LibraryChangedEvent => ({
  scanId,
  rootAvailable: true,
  tree: t,
  added: [],
  removed: [],
  ...extra,
});

describe("library store", () => {
  it("applyScan: дерево, реестр треков, ready", () => {
    useLibraryStore.getState().applyScan(scan("/m"));
    const s = useLibraryStore.getState();
    expect(s).toMatchObject({ root: "/m", scanId: 1, status: "ready", error: null });
    expect(s.tree?.folders[0]?.files).toEqual(["/m/sub/a.mp3"]);
    expect(useTracksStore.getState().tracks["/m/sub/a.mp3"]).toBeDefined();
  });

  it("повторный applyScan не затирает теги неизменённых файлов", () => {
    const id = "/m/sub/a.mp3";
    useLibraryStore.getState().applyScan(scan("/m"));
    useLibraryStore.getState().applyMeta({ scanId: 1, tracks: [makeTrack(id, { title: "T" })] });
    flush();
    useLibraryStore.getState().applyScan(scan("/m", 2));
    expect(useTracksStore.getState().tracks[id]?.title).toBe("T");
  });

  it("applyMeta: upsert; чужой scanId игнорируется", () => {
    const id = "/m/sub/a.mp3";
    useLibraryStore.getState().applyScan(scan("/m", 5));
    useLibraryStore.getState().applyMeta({ scanId: 4, tracks: [makeTrack(id, { title: "old" })] });
    flush();
    expect(useTracksStore.getState().tracks[id]?.title).toBeNull();
    useLibraryStore.getState().applyMeta({ scanId: 5, tracks: [makeTrack(id, { title: "new", duration: 9 })] });
    flush();
    expect(useTracksStore.getState().tracks[id]).toMatchObject({ title: "new", duration: 9 });
  });

  it("applyMeta: invalidate только для треков с другим size/mtime", () => {
    const id = "/m/sub/a.mp3";
    useLibraryStore.getState().applyScan(scan("/m", 5));
    flush();
    const spy = vi.spyOn(peaksService, "invalidate");
    useLibraryStore.getState().applyMeta({ scanId: 5, tracks: [makeTrack(id, { title: "первичные теги" })] });
    expect(spy).toHaveBeenLastCalledWith([]);
    useLibraryStore.getState().applyMeta({ scanId: 5, tracks: [makeTrack(id, { mtime: 99 })] });
    expect(spy).toHaveBeenLastCalledWith([id]);
    spy.mockRestore();
  });

  it("applyChanged: дерево заменяется, added добавляется, removed чистится из реестра (нет ссылок)", () => {
    const a = "/m/sub/a.mp3";
    const b = "/m/sub/b.mp3";
    useLibraryStore.getState().applyScan(scan("/m", 3));
    useLibraryStore.getState().applyChanged(changed(3, tree("/m", [b]), { added: [makeTrack(b)], removed: [a] }));
    flush();
    expect(useLibraryStore.getState().tree?.folders[0]?.files).toEqual([b]);
    expect(useTracksStore.getState().tracks[a]).toBeUndefined();
    expect(useTracksStore.getState().tracks[b]).toBeDefined();
  });

  it("applyChanged: чужой scanId игнорируется", () => {
    useLibraryStore.getState().applyScan(scan("/m", 3));
    useLibraryStore.getState().applyChanged(changed(2, tree("/m", []), { added: [makeTrack("/z")] }));
    flush();
    expect(useLibraryStore.getState().tree?.folders[0]?.files).toHaveLength(1);
    expect(useTracksStore.getState().tracks["/z"]).toBeUndefined();
  });

  it("rootAvailable: false оставляет дерево и реестр, true снимает флаг", () => {
    const a = "/m/sub/a.mp3";
    useLibraryStore.getState().applyScan(scan("/m", 3));
    useLibraryStore.getState().applyChanged(changed(3, tree("/m", []), { rootAvailable: false }));
    flush();
    expect(useLibraryStore.getState().rootAvailable).toBe(false);
    expect(useTracksStore.getState().tracks[a]).toBeDefined();
    useLibraryStore.getState().applyChanged(changed(3, tree("/m", [a])));
    expect(useLibraryStore.getState().rootAvailable).toBe(true);
  });

  it("toggleFolder / setExpanded", () => {
    const s = useLibraryStore.getState();
    s.toggleFolder("/m/a");
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/a"]);
    useLibraryStore.getState().setExpanded("/m/b", true);
    useLibraryStore.getState().setExpanded("/m/b", true);
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/a", "/m/b"]);
    useLibraryStore.getState().toggleFolder("/m/a");
    useLibraryStore.getState().setExpanded("/m/b", false);
    expect(useLibraryStore.getState().expandedFolders).toEqual([]);
  });

  it("chooseRoot: отмена диалога ничего не меняет", async () => {
    pick.mockResolvedValue(null);
    await useLibraryStore.getState().chooseRoot();
    expect(scanFn).not.toHaveBeenCalled();
    expect(useLibraryStore.getState()).toMatchObject({ status: "idle", picking: false });
  });

  it("chooseRoot: сканирует с монотонным scanId и применяет", async () => {
    pick.mockResolvedValue("/m");
    scanFn.mockResolvedValue(scan("/m", 1));
    await useLibraryStore.getState().chooseRoot();
    expect(scanFn).toHaveBeenCalledWith("/m", 1);
    expect(useLibraryStore.getState()).toMatchObject({ root: "/m", status: "ready", pendingScanId: null, lastScanId: 1 });
  });

  it("ошибка первого сканирования -> status error с текстом AppError, корень не выставлен", async () => {
    pick.mockResolvedValue("/m");
    scanFn.mockRejectedValue({ code: "notFound", message: "Папка не найдена" });
    await useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState()).toMatchObject({ status: "error", error: "Папка не найдена", root: null });
  });

  it("ошибка смены папки не трогает текущую библиотеку", async () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    useLibraryStore.getState().toggleFolder("/m/sub");
    pick.mockResolvedValue("/bad");
    scanFn.mockRejectedValue({ code: "permissionDenied", message: "Нет доступа" });
    await useLibraryStore.getState().chooseRoot();
    const s = useLibraryStore.getState();
    expect(s).toMatchObject({ root: "/m", scanId: 1, status: "ready", error: "Нет доступа", expandedFolders: ["/m/sub"] });
    expect(s.tree?.path).toBe("/m");
  });

  it("ошибка диалога: только плашка, статус не меняется", async () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    pick.mockRejectedValue({ code: "internal", message: "Диалог упал" });
    await useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState()).toMatchObject({ status: "ready", error: "Диалог упал", picking: false });
  });

  it("смена корня сворачивает папки, пересканирование сохраняет", async () => {
    useLibraryStore.getState().applyScan(scan("/m"));
    useLibraryStore.getState().toggleFolder("/m/sub");
    scanFn.mockResolvedValueOnce(scan("/m", 1));
    await useLibraryStore.getState().rescan();
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/sub"]);
    pick.mockResolvedValue("/n");
    scanFn.mockResolvedValueOnce(scan("/n", 2));
    await useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState()).toMatchObject({ root: "/n", expandedFolders: [] });
  });

  it("chooseRoot при root === null не сбрасывает заранее заданное раскрытие", async () => {
    useLibraryStore.setState({ expandedFolders: ["/m/sub"] });
    pick.mockResolvedValue("/m");
    scanFn.mockResolvedValue(scan("/m", 1));
    await useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/sub"]);
  });

  it("rescan без корня ничего не делает", async () => {
    await useLibraryStore.getState().rescan();
    expect(scanFn).not.toHaveBeenCalled();
  });

  it("picking: пока идёт диалог и сканирование, повторный вход игнорируется", async () => {
    const dlg = deferred<string | null>();
    pick.mockReturnValue(dlg.promise);
    const p1 = useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState().picking).toBe(true);
    await useLibraryStore.getState().chooseRoot();
    await vi.waitFor(() => expect(pick).toHaveBeenCalledTimes(1));
    dlg.resolve(null);
    await p1;
    expect(useLibraryStore.getState().picking).toBe(false);
  });
});

describe("ошибки и раскрытие", () => {
  it("обычное changed не снимает ошибку смены папки", () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    useLibraryStore.setState({ error: "Диалог упал" });
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", ["/m/sub/a.mp3"])));
    expect(useLibraryStore.getState().error).toBe("Диалог упал");
  });

  it("восстановление корня (false → true) снимает ошибку недоступности, но не SUBSCRIBE_ERROR и не ошибку диалога", async () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    useLibraryStore.getState().applyChanged(changed(1, tree("/m"), { rootAvailable: false }));
    scanFn.mockRejectedValueOnce({ code: "io", message: "Диск отключён" });
    await useLibraryStore.getState().rescan();
    expect(useLibraryStore.getState().error).toBe("Диск отключён");
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", ["/m/sub/a.mp3"])));
    expect(useLibraryStore.getState()).toMatchObject({ error: null, rootAvailable: true });

    useLibraryStore.getState().applyChanged(changed(1, tree("/m"), { rootAvailable: false }));
    useLibraryStore.setState({ error: SUBSCRIBE_ERROR, errorWhileUnavailable: true });
    useLibraryStore.getState().applyChanged(changed(1, tree("/m")));
    expect(useLibraryStore.getState().error).toBe(SUBSCRIBE_ERROR);

    useLibraryStore.getState().applyChanged(changed(1, tree("/m"), { rootAvailable: false }));
    pick.mockRejectedValueOnce({ code: "io", message: "Диалог упал" });
    await useLibraryStore.getState().chooseRoot();
    useLibraryStore.getState().applyChanged(changed(1, tree("/m")));
    expect(useLibraryStore.getState().error).toBe("Диалог упал");
  });

  it("dismissError скрывает плашку", () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    useLibraryStore.setState({ error: "x" });
    useLibraryStore.getState().dismissError();
    expect(useLibraryStore.getState().error).toBeNull();
  });

  it("applyScan и changed обрезают раскрытие по дереву; при root === null заданное раскрытие живёт до скана", () => {
    useLibraryStore.setState({ expandedFolders: ["/m/sub", "/m/gone"] });
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/sub", "/m/gone"]);
    useLibraryStore.getState().applyScan(scan("/m", 1));
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/sub"]);
    useLibraryStore.getState().applyChanged(changed(1, { ...tree("/m"), folders: [] }));
    expect(useLibraryStore.getState().expandedFolders).toEqual([]);
  });

  it("смена корня сбрасывает listState", () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    useLibraryStore.setState({ listState: { snapshot: {} as never, tree: null, expandedFolders: [] } });
    useLibraryStore.getState().applyScan(scan("/m", 2));
    expect(useLibraryStore.getState().listState).not.toBeNull();
    useLibraryStore.getState().applyScan(scan("/n", 3));
    expect(useLibraryStore.getState().listState).toBeNull();
  });
});

describe("D-18: scanId и ранние события", () => {
  it("meta и changed для pending приходят раньше ответа: meta сразу, changed после applyScan", async () => {
    const id = "/m/sub/a.mp3";
    const b = "/m/sub/b.mp3";
    const resp = deferred<LibraryScan>();
    scanFn.mockReturnValue(resp.promise);
    useLibraryStore.setState({ root: "/m" });
    const p = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalledWith("/m", 1));
    expect(useLibraryStore.getState().pendingScanId).toBe(1);

    useLibraryStore.getState().applyMeta({ scanId: 1, tracks: [makeTrack(id, { title: "early" })] });
    flush();
    expect(useTracksStore.getState().tracks[id]?.title).toBe("early");

    useLibraryStore.getState().applyChanged(changed(1, tree("/m", [b]), { added: [makeTrack(b)] }));
    expect(useLibraryStore.getState().tree).toBeNull();

    resp.resolve(scan("/m", 1, [id]));
    await p;
    const s = useLibraryStore.getState();
    expect(s.tree?.folders[0]?.files).toEqual([b]); // changed новее дерева из ответа
    expect(s).toMatchObject({ scanId: 1, pendingScanId: null, pendingChanged: [] });
    expect(useTracksStore.getState().tracks[id]).toBeUndefined(); // удалён: его нет в новом дереве
    expect(useTracksStore.getState().tracks[b]).toBeDefined();
  });

  it("устаревший ответ игнорируется", async () => {
    const first = deferred<LibraryScan>();
    const second = deferred<LibraryScan>();
    scanFn.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    useLibraryStore.setState({ root: "/m" });
    const p1 = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalledTimes(1));
    useLibraryStore.setState({ picking: false }); // имитация второго запроса не из UI (автосканирование)
    const p2 = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalledTimes(2));
    second.resolve(scan("/m", 2));
    await p2;
    first.resolve(scan("/old", 1));
    await p1;
    expect(useLibraryStore.getState()).toMatchObject({ root: "/m", scanId: 2, status: "ready" });
  });

  it("устаревшая ошибка и superseded игнорируются молча", async () => {
    const first = deferred<LibraryScan>();
    scanFn.mockReturnValueOnce(first.promise).mockResolvedValueOnce(scan("/m", 2));
    useLibraryStore.setState({ root: "/m" });
    const p1 = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalledTimes(1));
    useLibraryStore.setState({ picking: false });
    await useLibraryStore.getState().rescan();
    first.reject({ code: "io", message: "boom" });
    await p1;
    expect(useLibraryStore.getState()).toMatchObject({ status: "ready", error: null });
  });

  it("superseded для последнего scanId — сбой: плашка, без зависшего «Сканирование…»", async () => {
    useLibraryStore.getState().applyScan(scan("/m", 1));
    scanFn.mockRejectedValueOnce({ code: "superseded", message: "Запрос устарел" });
    await useLibraryStore.getState().rescan();
    expect(useLibraryStore.getState()).toMatchObject({
      status: "ready",
      error: SCAN_START_ERROR,
      picking: false,
      pendingScanId: null,
      pendingChanged: [],
    });
  });

  it("superseded без библиотеки: status idle, SCAN_START_ERROR", async () => {
    useLibraryStore.setState({ root: "/m" });
    scanFn.mockRejectedValueOnce({ code: "superseded", message: "Запрос устарел" });
    await useLibraryStore.getState().rescan();
    expect(useLibraryStore.getState()).toMatchObject({
      status: "idle",
      error: SCAN_START_ERROR,
      picking: false,
      pendingScanId: null,
    });
  });

  it("несколько отложенных changed применяются по порядку", async () => {
    const [a, b, c] = ["/m/sub/a.mp3", "/m/sub/b.mp3", "/m/sub/c.mp3"] as const;
    const resp = deferred<LibraryScan>();
    scanFn.mockReturnValue(resp.promise);
    useLibraryStore.setState({ root: "/m" });
    const p = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalled());
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", [a, b]), { added: [makeTrack(b)] }));
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", [b, c]), { added: [makeTrack(c)], removed: [a] }));
    expect(useLibraryStore.getState().pendingChanged).toHaveLength(2);
    resp.resolve(scan("/m", 1, [a]));
    await p;
    flush();
    expect(useLibraryStore.getState().tree?.folders[0]?.files).toEqual([b, c]);
    const reg = useTracksStore.getState().tracks;
    expect(reg[a]).toBeUndefined();
    expect(reg[b]).toBeDefined();
    expect(reg[c]).toBeDefined();
  });

  it("отложенный changed с rootAvailable: false: дерево и реестр остаются", async () => {
    const a = "/m/sub/a.mp3";
    const resp = deferred<LibraryScan>();
    scanFn.mockReturnValue(resp.promise);
    useLibraryStore.setState({ root: "/m" });
    const p = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalled());
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", []), { rootAvailable: false }));
    resp.resolve(scan("/m", 1, [a]));
    await p;
    flush();
    expect(useLibraryStore.getState().rootAvailable).toBe(false);
    expect(useTracksStore.getState().tracks[a]).toBeDefined();
  });

  it("ошибка ответа очищает отложенные changed", async () => {
    const resp = deferred<LibraryScan>();
    scanFn.mockReturnValue(resp.promise);
    useLibraryStore.setState({ root: "/m" });
    const p = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalled());
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", []), {}));
    resp.reject({ code: "io", message: "boom" });
    await p;
    expect(useLibraryStore.getState()).toMatchObject({ pendingChanged: [], pendingScanId: null, tree: null });
  });

  it("meta до ответа + отложенный changed: теги сохраняются", async () => {
    const b = "/m/sub/b.mp3";
    const resp = deferred<LibraryScan>();
    scanFn.mockReturnValue(resp.promise);
    useLibraryStore.setState({ root: "/m" });
    const p = useLibraryStore.getState().rescan();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalled());
    useLibraryStore.getState().applyMeta({ scanId: 1, tracks: [makeTrack(b, { title: "tagged" })] });
    useLibraryStore.getState().applyChanged(changed(1, tree("/m", [b]), { added: [makeTrack(b)] }));
    resp.resolve(scan("/m", 1, []));
    await p;
    flush();
    expect(useTracksStore.getState().tracks[b]?.title).toBe("tagged");
  });
});

describe("init", () => {
  const unMeta = vi.fn();
  const unChanged = vi.fn();
  beforeEach(() => {
    unMeta.mockReset();
    unChanged.mockReset();
  });

  it("двойной вызов не создаёт двойной подписки; dispose снимает обе", async () => {
    listenMeta.mockResolvedValue(unMeta);
    listenChanged.mockResolvedValue(unChanged);
    const a = useLibraryStore.getState().init();
    const b = useLibraryStore.getState().init();
    expect(b).toBe(a);
    await a.ready;
    expect(listenMeta).toHaveBeenCalledTimes(1);
    expect(listenChanged).toHaveBeenCalledTimes(1);
    a.dispose();
    a.dispose();
    expect(unMeta).toHaveBeenCalledTimes(1);
    expect(unChanged).toHaveBeenCalledTimes(1);
  });

  it("StrictMode: init, dispose, init — вторая подписка независима", async () => {
    listenMeta.mockResolvedValue(unMeta);
    listenChanged.mockResolvedValue(unChanged);
    const a = useLibraryStore.getState().init();
    a.dispose();
    const b = useLibraryStore.getState().init();
    expect(b).not.toBe(a);
    await Promise.all([a.ready, b.ready]);
    expect(unMeta).toHaveBeenCalledTimes(1); // первая отписалась после резолва
    b.dispose();
    expect(unMeta).toHaveBeenCalledTimes(2);
  });

  it("dispose до резолва listen: отписка после резолва", async () => {
    const m = deferred<() => void>();
    const c = deferred<() => void>();
    listenMeta.mockReturnValue(m.promise);
    listenChanged.mockReturnValue(c.promise);
    const h = useLibraryStore.getState().init();
    h.dispose();
    m.resolve(unMeta);
    c.resolve(unChanged);
    await h.ready;
    expect(unMeta).toHaveBeenCalledTimes(1);
    expect(unChanged).toHaveBeenCalledTimes(1);
  });

  it("отказ listen: ready отклоняется, в сторе ошибка, установленная подписка снята", async () => {
    listenMeta.mockResolvedValue(unMeta);
    listenChanged.mockRejectedValue(new Error("no"));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const h = useLibraryStore.getState().init();
    await expect(h.ready).rejects.toThrow("no");
    expect(useLibraryStore.getState()).toMatchObject({ status: "error", error: SUBSCRIBE_ERROR });
    expect(unMeta).toHaveBeenCalledTimes(1);
  });

  it("chooseRoot ждёт ready", async () => {
    const m = deferred<() => void>();
    listenMeta.mockReturnValue(m.promise);
    listenChanged.mockResolvedValue(unChanged);
    const h = useLibraryStore.getState().init();
    pick.mockResolvedValue(null);
    const p = useLibraryStore.getState().chooseRoot();
    await Promise.resolve();
    expect(pick).not.toHaveBeenCalled();
    m.resolve(unMeta);
    await p;
    expect(pick).toHaveBeenCalled();
    h.dispose();
  });

  it("повтор подписки по действию пользователя: после отказа следующее действие подписывается заново", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    listenMeta.mockResolvedValue(unMeta);
    listenChanged.mockRejectedValueOnce(new Error("no"));
    pick.mockResolvedValue(null);
    await useLibraryStore.getState().chooseRoot();
    expect(pick).not.toHaveBeenCalled();
    expect(useLibraryStore.getState()).toMatchObject({ status: "error", error: SUBSCRIBE_ERROR, picking: false });

    listenChanged.mockResolvedValue(unChanged);
    await useLibraryStore.getState().chooseRoot();
    expect(listenMeta).toHaveBeenCalledTimes(2);
    expect(pick).toHaveBeenCalledTimes(1);
    expect(useLibraryStore.getState()).toMatchObject({ status: "idle", error: null });
  });

  it("повторный отказ подписки: действие прервано, ошибка остаётся", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    listenChanged.mockRejectedValue(new Error("no"));
    await useLibraryStore.getState().chooseRoot();
    await useLibraryStore.getState().chooseRoot();
    expect(pick).not.toHaveBeenCalled();
    expect(scanFn).not.toHaveBeenCalled();
    expect(useLibraryStore.getState()).toMatchObject({ status: "error", error: SUBSCRIBE_ERROR });
  });
});
