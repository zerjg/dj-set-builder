import { create } from "zustand";

export interface UiState {
  libraryPanelCollapsed: boolean;
  playlistPanelCollapsed: boolean;
  toggleLibraryPanel: () => void;
  togglePlaylistPanel: () => void;
  setLibraryPanelCollapsed: (v: boolean) => void;
  setPlaylistPanelCollapsed: (v: boolean) => void;
}

export const useUiStore = create<UiState>()((set) => ({
  libraryPanelCollapsed: false,
  playlistPanelCollapsed: false,
  toggleLibraryPanel: () => set((s) => ({ libraryPanelCollapsed: !s.libraryPanelCollapsed })),
  togglePlaylistPanel: () => set((s) => ({ playlistPanelCollapsed: !s.playlistPanelCollapsed })),
  setLibraryPanelCollapsed: (v) => set({ libraryPanelCollapsed: v }),
  setPlaylistPanelCollapsed: (v) => set({ playlistPanelCollapsed: v }),
}));
