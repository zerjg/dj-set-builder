import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FolderNode, LibraryScan } from "@/ipc";
import { commands } from "@/ipc";
import { makeTrack } from "@/test/factories";
import { useLibraryStore } from "./library";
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

beforeEach(() => {
  vi.clearAllMocks();
  useLibraryStore.setState({ root: null, scanId: null, tree: null, status: "idle", error: null, expandedFolders: [] });
  useTracksStore.setState({ tracks: {} });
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
    useLibraryStore.getState().applyScan(scan("/m", 2));
    expect(useTracksStore.getState().tracks[id]?.title).toBe("T");
  });

  it("applyMeta: upsert; чужой scanId игнорируется", () => {
    const id = "/m/sub/a.mp3";
    useLibraryStore.getState().applyScan(scan("/m", 5));
    useLibraryStore.getState().applyMeta({ scanId: 4, tracks: [makeTrack(id, { title: "old" })] });
    expect(useTracksStore.getState().tracks[id]?.title).toBeNull();
    useLibraryStore.getState().applyMeta({ scanId: 5, tracks: [makeTrack(id, { title: "new", duration: 9 })] });
    expect(useTracksStore.getState().tracks[id]).toMatchObject({ title: "new", duration: 9 });
  });

  it("applyChanged: дерево заменяется, added upsert, removed остаются в реестре", () => {
    const a = "/m/sub/a.mp3";
    const b = "/m/sub/b.mp3";
    useLibraryStore.getState().applyScan(scan("/m", 3));
    useLibraryStore.getState().applyChanged({ scanId: 3, tree: tree("/m", [b]), added: [makeTrack(b)], removed: [a] });
    expect(useLibraryStore.getState().tree?.folders[0]?.files).toEqual([b]);
    expect(useTracksStore.getState().tracks[a]).toBeDefined();
    expect(useTracksStore.getState().tracks[b]).toBeDefined();
  });

  it("applyChanged: чужой scanId игнорируется", () => {
    useLibraryStore.getState().applyScan(scan("/m", 3));
    useLibraryStore.getState().applyChanged({ scanId: 2, tree: tree("/m", []), added: [makeTrack("/z")], removed: [] });
    expect(useLibraryStore.getState().tree?.folders[0]?.files).toHaveLength(1);
    expect(useTracksStore.getState().tracks["/z"]).toBeUndefined();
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
    expect(useLibraryStore.getState().status).toBe("idle");
  });

  it("chooseRoot: сканирует и применяет", async () => {
    pick.mockResolvedValue("/m");
    scanFn.mockResolvedValue(scan("/m"));
    await useLibraryStore.getState().chooseRoot();
    expect(scanFn).toHaveBeenCalledWith("/m");
    expect(useLibraryStore.getState()).toMatchObject({ root: "/m", status: "ready" });
  });

  it("ошибка сканирования -> status error с текстом AppError", async () => {
    pick.mockResolvedValue("/m");
    scanFn.mockRejectedValue({ code: "notFound", message: "Папка не найдена" });
    await useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState()).toMatchObject({ status: "error", error: "Папка не найдена" });
  });

  it("смена корня сворачивает папки, пересканирование сохраняет", async () => {
    useLibraryStore.getState().applyScan(scan("/m"));
    useLibraryStore.getState().toggleFolder("/m/sub");
    scanFn.mockResolvedValueOnce(scan("/m", 2));
    await useLibraryStore.getState().rescan();
    expect(useLibraryStore.getState().expandedFolders).toEqual(["/m/sub"]);
    pick.mockResolvedValue("/n");
    scanFn.mockResolvedValueOnce(scan("/n", 3));
    await useLibraryStore.getState().chooseRoot();
    expect(useLibraryStore.getState()).toMatchObject({ root: "/n", expandedFolders: [] });
  });

  it("rescan без корня ничего не делает", async () => {
    await useLibraryStore.getState().rescan();
    expect(scanFn).not.toHaveBeenCalled();
  });

  it("гонка: ответ устаревшего сканирования не перезаписывает новый", async () => {
    const first = deferred<LibraryScan>();
    const second = deferred<LibraryScan>();
    scanFn.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    pick.mockResolvedValueOnce("/old").mockResolvedValueOnce("/new");
    const p1 = useLibraryStore.getState().chooseRoot();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalledTimes(1));
    const p2 = useLibraryStore.getState().chooseRoot();
    await vi.waitFor(() => expect(scanFn).toHaveBeenCalledTimes(2));
    second.resolve(scan("/new", 2));
    await p2;
    first.resolve(scan("/old", 1));
    await p1;
    expect(useLibraryStore.getState()).toMatchObject({ root: "/new", scanId: 2, status: "ready" });
  });

  it("гонка: ошибка устаревшего сканирования игнорируется", async () => {
    const first = deferred<LibraryScan>();
    scanFn.mockReturnValueOnce(first.promise).mockResolvedValueOnce(scan("/m", 2));
    useLibraryStore.setState({ root: "/m" });
    const p1 = useLibraryStore.getState().rescan();
    await useLibraryStore.getState().rescan();
    first.reject({ code: "io", message: "boom" });
    await p1;
    expect(useLibraryStore.getState()).toMatchObject({ status: "ready", error: null });
  });
});
