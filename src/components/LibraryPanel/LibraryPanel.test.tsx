import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { VirtuosoMockContext } from "react-virtuoso";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { commands, events } from "@/ipc";
import type { FolderNode, LibraryScan } from "@/ipc";
import { SCAN_START_ERROR, SUBSCRIBE_ERROR, useLibraryStore } from "@/store/library";
import { makeTrack } from "@/test/factories";
import { useTracksStore } from "@/store/tracks";
import { useUiStore } from "@/store/ui";
import { LibraryPanel } from "./LibraryPanel";

vi.mock("@/ipc", () => ({
  commands: { pickLibraryRoot: vi.fn(), scanLibrary: vi.fn() },
  events: { libraryMeta: { listen: vi.fn() }, libraryChanged: { listen: vi.fn() } },
}));
const listenMeta = vi.mocked(events.libraryMeta.listen);
const listenChanged = vi.mocked(events.libraryChanged.listen);

const pick = vi.mocked(commands.pickLibraryRoot);
const scanFn = vi.mocked(commands.scanLibrary);

const A = "/Музыка/Альбом/Трек 1.mp3";
const tree: FolderNode = {
  name: "Музыка",
  path: "/Музыка",
  folders: [{ name: "Альбом", path: "/Музыка/Альбом", folders: [], files: [A] }],
  files: [],
};
const okScan: LibraryScan = {
  scanId: 1,
  root: "/Музыка",
  tree,
  tracks: [makeTrack(A, { title: "Трек", artist: "Артист", duration: 125 })],
};

const renderPanel = () =>
  render(
    <VirtuosoMockContext.Provider value={{ viewportHeight: 600, itemHeight: 40 }}>
      <LibraryPanel />
    </VirtuosoMockContext.Provider>,
  );

beforeEach(() => {
  listenMeta.mockResolvedValue(vi.fn());
  listenChanged.mockResolvedValue(vi.fn());
  useLibraryStore.getState().init().dispose(); // снять подписку прошлого теста
  vi.clearAllMocks();
  listenMeta.mockResolvedValue(vi.fn());
  listenChanged.mockResolvedValue(vi.fn());
  useLibraryStore.setState({
    root: null,
    scanId: null,
    tree: null,
    status: "idle",
    error: null,
    rootAvailable: true,
    picking: false,
    lastScanId: 0,
    pendingScanId: null,
    pendingChanged: [],
    listState: null,
    expandedFolders: [],
  });
  useTracksStore.getState().flushTracks();
  useTracksStore.setState({ tracks: {} });
  useUiStore.setState({ libraryPanelCollapsed: false });
});

describe("LibraryPanel", () => {
  it("пустое состояние: выбор папки, дерево, раскрытие", async () => {
    pick.mockResolvedValue("/Музыка");
    scanFn.mockResolvedValue(okScan);
    renderPanel();
    expect(screen.queryByRole("button", { name: "Пересканировать" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Выбрать папку с музыкой" }));
    const folder = await screen.findByRole("button", { name: /Альбом/ });
    expect(pick).toHaveBeenCalled();
    expect(scanFn).toHaveBeenCalledWith("/Музыка", 1);
    expect(screen.getByTitle("/Музыка")).toBeInTheDocument(); // путь корня
    expect(folder).toHaveAttribute("aria-expanded", "false");
    expect(within(folder).getByText("1")).toBeInTheDocument();
    expect(screen.queryByText("Трек — Артист")).toBeNull();

    await userEvent.click(folder);
    expect(screen.getByRole("button", { name: /Альбом/ })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Трек — Артист")).toBeInTheDocument();
    expect(screen.getByText("2:05")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Пересканировать" })).toBeEnabled();
  });

  it("отмена диалога: ничего не меняется", async () => {
    pick.mockResolvedValue(null);
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Выбрать папку с музыкой" }));
    expect(scanFn).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Выбрать папку с музыкой" })).toBeInTheDocument();
  });

  it("ошибка показывается с кнопкой выбора другой папки", async () => {
    pick.mockResolvedValue("/x");
    scanFn.mockRejectedValue({ code: "permissionDenied", message: "Нет доступа к папке" });
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Выбрать папку с музыкой" }));
    expect(await screen.findByText("Нет доступа к папке")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Выбрать другую папку" })).toBeInTheDocument();
  });

  it("сканирование: кнопки в заголовке неактивны", () => {
    useLibraryStore.setState({ root: "/m", status: "scanning" });
    renderPanel();
    expect(screen.getByText("Сканирование…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Сменить папку" })).toBeEnabled(); // picking = false
  });

  it("picking блокирует кнопки; без корня «Сменить папку» не показывается", () => {
    useLibraryStore.setState({ picking: true });
    const { unmount } = renderPanel();
    expect(screen.queryByRole("button", { name: "Сменить папку" })).toBeNull();
    expect(screen.getByRole("button", { name: "Выбрать папку с музыкой" })).toBeDisabled();
    unmount();
    useLibraryStore.setState({ root: "/Музыка", tree, status: "scanning" });
    renderPanel();
    expect(screen.getByRole("button", { name: "Сменить папку" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Пересканировать" })).toBeDisabled();
    expect(screen.getByRole("status")).toHaveTextContent("Сканирование…"); // плашка поверх дерева
    expect(screen.getByRole("button", { name: /Альбом/ })).toBeInTheDocument();
  });

  it("корень недоступен: плашка, приглушённое дерево; событие true снимает", async () => {
    useLibraryStore.getState().applyScan(okScan);
    renderPanel();
    act(() => {
      useLibraryStore.getState().applyChanged({ scanId: 1, rootAvailable: false, tree, added: [], removed: [] });
    });
    expect(screen.getByText("Папка недоступна")).toBeInTheDocument();
    const folder = screen.getByRole("button", { name: /Альбом/ });
    expect(folder.closest(".opacity-50")).not.toBeNull();
    await userEvent.click(folder); // клики по папкам работают
    expect(screen.getByRole("button", { name: /Альбом/ })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "Выбрать другую папку" })).toBeInTheDocument();
    scanFn.mockResolvedValue({ ...okScan, scanId: 1 });
    await userEvent.click(screen.getByRole("button", { name: "Повторить" }));
    expect(scanFn).toHaveBeenCalledWith("/Музыка", 1);
    expect(screen.queryByText("Папка недоступна")).toBeNull(); // успешный rescan тоже снимает плашку
    act(() => {
      useLibraryStore.setState({ rootAvailable: false });
      useLibraryStore.getState().applyChanged({ scanId: 1, rootAvailable: true, tree, added: [], removed: [] });
    });
    expect(screen.queryByText("Папка недоступна")).toBeNull();
  });

  it("обычное changed не снимает плашку ошибки; «×» скрывает её", async () => {
    useLibraryStore.getState().applyScan(okScan);
    useLibraryStore.setState({ error: "Диалог упал" });
    renderPanel();
    act(() => {
      useLibraryStore.getState().applyChanged({ scanId: 1, rootAvailable: true, tree, added: [], removed: [] });
    });
    expect(screen.getByText("Диалог упал")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Скрыть" }));
    expect(screen.queryByText("Диалог упал")).toBeNull();
  });

  it("superseded без дерева: экран выбора папки с сообщением", async () => {
    pick.mockResolvedValue("/Музыка");
    scanFn.mockRejectedValue({ code: "superseded", message: "Запрос устарел" });
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Выбрать папку с музыкой" }));
    expect(await screen.findByText(SCAN_START_ERROR)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Выбрать папку с музыкой" })).toBeInTheDocument();
  });

  it("ошибка смены папки: плашка над деревом, дерево остаётся", async () => {
    useLibraryStore.getState().applyScan(okScan);
    pick.mockResolvedValue("/bad");
    scanFn.mockRejectedValue({ code: "notFound", message: "Папка не найдена" });
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Сменить папку" }));
    expect(await screen.findByText("Папка не найдена")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Альбом/ })).toBeInTheDocument();
  });

  it("сворачивание: список размонтируется, при разворачивании состояние восстанавливается", () => {
    useLibraryStore.getState().applyScan(okScan);
    useLibraryStore.getState().toggleFolder("/Музыка/Альбом");
    renderPanel();
    expect(screen.getByText("Трек — Артист")).toBeInTheDocument();
    expect(useLibraryStore.getState().listState).toBeNull();
    act(() => useUiStore.getState().setLibraryPanelCollapsed(true));
    expect(screen.queryByRole("button", { name: /Альбом/ })).toBeNull();
    expect(useLibraryStore.getState().listState).not.toBeNull();
    act(() => useUiStore.getState().setLibraryPanelCollapsed(false));
    expect(screen.getByRole("button", { name: /Альбом/ })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Трек — Артист")).toBeInTheDocument();
  });

  it("снимок списка не применяется, если раскрытие изменилось, пока панель была свёрнута", () => {
    useLibraryStore.getState().applyScan(okScan);
    useLibraryStore.getState().toggleFolder("/Музыка/Альбом");
    renderPanel();
    act(() => useUiStore.getState().setLibraryPanelCollapsed(true));
    const saved = useLibraryStore.getState().listState;
    expect(saved?.tree).toBe(useLibraryStore.getState().tree);
    expect(saved?.expandedFolders).toBe(useLibraryStore.getState().expandedFolders);
    useLibraryStore.getState().toggleFolder("/Музыка/Альбом");
    act(() => useUiStore.getState().setLibraryPanelCollapsed(false));
    expect(screen.getByRole("button", { name: /Альбом/ })).toHaveAttribute("aria-expanded", "false");
  });

  it("ошибка подписки без библиотеки: кнопка «Повторить»", () => {
    useLibraryStore.setState({ status: "error", error: SUBSCRIBE_ERROR });
    renderPanel();
    expect(screen.getByRole("button", { name: "Повторить" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Выбрать другую папку" })).toBeNull();
  });

  it("пустая библиотека", () => {
    useLibraryStore.setState({ root: "/m", status: "ready", tree: { name: "m", path: "/m", folders: [], files: [] } });
    renderPanel();
    expect(screen.getByText("В папке нет поддерживаемых аудиофайлов")).toBeInTheDocument();
  });
});
