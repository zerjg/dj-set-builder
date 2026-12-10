import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { VirtuosoMockContext } from "react-virtuoso";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { commands } from "@/ipc";
import type { FolderNode, LibraryScan } from "@/ipc";
import { useLibraryStore } from "@/store/library";
import { makeTrack } from "@/test/factories";
import { useTracksStore } from "@/store/tracks";
import { useUiStore } from "@/store/ui";
import { LibraryPanel } from "./LibraryPanel";

vi.mock("@/ipc", () => ({
  commands: { pickLibraryRoot: vi.fn(), scanLibrary: vi.fn() },
  events: { libraryMeta: { listen: vi.fn() }, libraryChanged: { listen: vi.fn() } },
}));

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
  vi.clearAllMocks();
  useLibraryStore.setState({ root: null, scanId: null, tree: null, status: "idle", error: null, expandedFolders: [] });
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
    expect(scanFn).toHaveBeenCalledWith("/Музыка");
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
    expect(screen.getByRole("button", { name: "Сменить папку" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Пересканировать" })).toBeDisabled();
  });

  it("пустая библиотека", () => {
    useLibraryStore.setState({ root: "/m", status: "ready", tree: { name: "m", path: "/m", folders: [], files: [] } });
    renderPanel();
    expect(screen.getByText("В папке нет поддерживаемых аудиофайлов")).toBeInTheDocument();
  });
});
