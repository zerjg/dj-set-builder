import { create } from "zustand";
import { DEFAULT_SECTIONS } from "@/config/sections";
import { defaultSetName, normalizeSetName } from "@/lib/setName";
import type { Section, SectionId } from "@/types";

/** Пять секций по умолчанию (SET-01, §5.3). */
export function createDefaultSections(): Section[] {
  return DEFAULT_SECTIONS.map((d) => ({ ...d, collapsed: false, entries: [] }));
}

export function withSectionCollapsed(sections: Section[], id: SectionId, collapsed?: boolean): Section[] {
  return sections.map((s) => (s.id === id ? { ...s, collapsed: collapsed ?? !s.collapsed } : s));
}

export interface SetState {
  setName: string;
  sections: Section[];
  /** Пустое/пробельное название игнорируется; иначе сохраняется trim. */
  setSetName: (name: string) => void;
  toggleSectionCollapsed: (id: SectionId) => void;
  setSectionCollapsed: (id: SectionId, v: boolean) => void;
}

export const useSetStore = create<SetState>()((set) => ({
  setName: defaultSetName(new Date()),
  sections: createDefaultSections(),
  setSetName: (name) => {
    const n = normalizeSetName(name);
    if (n !== null) set({ setName: n });
  },
  toggleSectionCollapsed: (id) => set((s) => ({ sections: withSectionCollapsed(s.sections, id) })),
  setSectionCollapsed: (id, v) => set((s) => ({ sections: withSectionCollapsed(s.sections, id, v) })),
}));
