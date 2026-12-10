import { create } from "zustand";

export const DEFAULT_PANEL_WIDTH = 320;
export const MIN_PANEL_WIDTH = 220;
export const MAX_PANEL_WIDTH = 520;

export function panelWidth(value: number | null | undefined): number {
  if (value == null || !Number.isFinite(value)) return DEFAULT_PANEL_WIDTH;
  return Math.min(MAX_PANEL_WIDTH, Math.max(MIN_PANEL_WIDTH, Math.round(value)));
}

export interface UiState {
  libraryPanelCollapsed: boolean;
  playlistPanelCollapsed: boolean;
  libraryPanelWidth: number;
  playlistPanelWidth: number;
  toggleLibraryPanel: () => void;
  togglePlaylistPanel: () => void;
  setLibraryPanelCollapsed: (v: boolean) => void;
  setPlaylistPanelCollapsed: (v: boolean) => void;
  setLibraryPanelWidth: (v: number) => void;
  setPlaylistPanelWidth: (v: number) => void;
}

export const useUiStore = create<UiState>()((set) => ({
  libraryPanelCollapsed: false,
  playlistPanelCollapsed: false,
  libraryPanelWidth: DEFAULT_PANEL_WIDTH,
  playlistPanelWidth: DEFAULT_PANEL_WIDTH,
  toggleLibraryPanel: () => set((s) => ({ libraryPanelCollapsed: !s.libraryPanelCollapsed })),
  togglePlaylistPanel: () => set((s) => ({ playlistPanelCollapsed: !s.playlistPanelCollapsed })),
  setLibraryPanelCollapsed: (v) => set({ libraryPanelCollapsed: v }),
  setPlaylistPanelCollapsed: (v) => set({ playlistPanelCollapsed: v }),
  setLibraryPanelWidth: (v) => set({ libraryPanelWidth: panelWidth(v) }),
  setPlaylistPanelWidth: (v) => set({ playlistPanelWidth: panelWidth(v) }),
}));
