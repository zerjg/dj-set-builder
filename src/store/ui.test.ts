import { beforeEach, describe, expect, it } from "vitest";
import { useUiStore } from "./ui";

beforeEach(() => {
  useUiStore.setState({ libraryPanelCollapsed: false, playlistPanelCollapsed: false });
});

describe("ui store", () => {
  it("переключает панели независимо", () => {
    useUiStore.getState().toggleLibraryPanel();
    expect(useUiStore.getState().libraryPanelCollapsed).toBe(true);
    expect(useUiStore.getState().playlistPanelCollapsed).toBe(false);
    useUiStore.getState().togglePlaylistPanel();
    expect(useUiStore.getState().playlistPanelCollapsed).toBe(true);
    useUiStore.getState().toggleLibraryPanel();
    expect(useUiStore.getState().libraryPanelCollapsed).toBe(false);
  });
  it("set*Collapsed", () => {
    useUiStore.getState().setLibraryPanelCollapsed(true);
    useUiStore.getState().setPlaylistPanelCollapsed(true);
    expect(useUiStore.getState()).toMatchObject({ libraryPanelCollapsed: true, playlistPanelCollapsed: true });
  });
});
