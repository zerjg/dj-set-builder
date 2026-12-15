import { create } from "zustand";
import type { EntryId } from "@/types";

/** Список, где выделена запись (TRK-09): выделяются только строки плейлиста и сета. */
export type SelectionList = "playlist" | "set";

export interface Selection {
  list: SelectionList;
  entryId: EntryId;
}

interface SelectionState {
  selected: Selection | null;
  select: (selection: Selection) => void;
  /** KEY-05 и после удаления. */
  clear: () => void;
}

export const useSelectionStore = create<SelectionState>()((set) => ({
  selected: null,
  select: (selected) => set((s) => (s.selected?.list === selected.list && s.selected.entryId === selected.entryId ? s : { selected })),
  clear: () => set((s) => (s.selected === null ? s : { selected: null })),
}));
