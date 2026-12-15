import { uuidV4 } from "@/lib/uuid";
import { create } from "zustand";
import { DEFAULT_SECTIONS } from "@/config/sections";
import { defaultSetName, normalizeSetName } from "@/lib/setName";
import type { Entry, Section, SectionId, TrackId } from "@/types";

/** Секции по умолчанию (SET-01, §5.3). */
export function createDefaultSections(): Section[] {
  return DEFAULT_SECTIONS.map((d) => ({ ...d, collapsed: false, entries: [] }));
}

export function withSectionCollapsed(sections: Section[], id: SectionId, collapsed?: boolean): Section[] {
  return sections.map((s) => (s.id === id ? { ...s, collapsed: collapsed ?? !s.collapsed } : s));
}

export interface SetState {
  setName: string;
  insertTracks: (section: SectionId, ids: TrackId[], index?: number) => void;
  moveEntry: (entryId: string, section: SectionId, index?: number) => void;
  removeEntry: (entryId: string) => void;
  sections: Section[];
  /** Пустое/пробельное название игнорируется; иначе сохраняется trim. */
  setSetName: (name: string) => void;
  toggleSectionCollapsed: (id: SectionId) => void;
  setSectionCollapsed: (id: SectionId, v: boolean) => void;
  /** SET-09: пустое/пробельное название игнорируется; иначе сохраняется trim. */
  renameSection: (id: SectionId, name: string) => void;
  /** SET-09: цвет `#RRGGBB`; другие значения игнорируются. */
  setSectionColor: (id: SectionId, color: string) => void;
  /** SET-09: названия и цвета по умолчанию (§5.3); записи и сворачивание не меняются. */
  resetSectionAppearance: () => void;
}

const HEX_COLOR = /^#[0-9a-f]{6}$/i;

function patchSection(sections: Section[], id: SectionId, patch: Partial<Section>): Section[] {
  return sections.map((s) => (s.id === id && Object.entries(patch).some(([k, v]) => s[k as keyof Section] !== v) ? { ...s, ...patch } : s));
}

export const useSetStore = create<SetState>()((set) => ({
  setName: defaultSetName(new Date()),
  sections: createDefaultSections(),
  insertTracks: (section, ids, index) => set((s) => ({ sections: s.sections.map((x) => {
    if (x.id !== section) return x;
    const entries = [...x.entries]; entries.splice(index ?? entries.length, 0, ...ids.map((trackId) => ({ entryId: uuidV4(), trackId })));
    return { ...x, entries };
  }) })),
  removeEntry: (entryId) => set((s) => ({ sections: s.sections.map((x) => (x.entries.some((e) => e.entryId === entryId) ? { ...x, entries: x.entries.filter((e) => e.entryId !== entryId) } : x)) })),
  moveEntry: (entryId, section, index) => set((s) => {
    let found: Entry | undefined;
    let oldIndex = -1; let oldSection: SectionId | undefined;
    for (const x of s.sections) { const i = x.entries.findIndex((e) => e.entryId === entryId); if (i >= 0) { found = x.entries[i]; oldIndex = i; oldSection = x.id; break; } }
    if (!found || !s.sections.some((x) => x.id === section)) return s;
    const entry = found;
    return { sections: s.sections.map((x) => {
      if (x.id !== oldSection && x.id !== section) return x;
      const entries = x.entries.filter((e) => e.entryId !== entryId);
      if (x.id === section) { const target = index ?? x.entries.length; entries.splice(Math.max(0, target - (oldSection === section && oldIndex < target ? 1 : 0)), 0, entry); }
      return { ...x, entries };
    }) };
  }),
  setSetName: (name) => {
    const n = normalizeSetName(name);
    if (n !== null) set({ setName: n });
  },
  toggleSectionCollapsed: (id) => set((s) => ({ sections: withSectionCollapsed(s.sections, id) })),
  setSectionCollapsed: (id, v) => set((s) => ({ sections: withSectionCollapsed(s.sections, id, v) })),
  renameSection: (id, name) => {
    const n = name.trim();
    if (n) set((s) => ({ sections: patchSection(s.sections, id, { name: n }) }));
  },
  setSectionColor: (id, color) => {
    if (HEX_COLOR.test(color)) set((s) => ({ sections: patchSection(s.sections, id, { color: color.toUpperCase() }) }));
  },
  resetSectionAppearance: () => set((s) => ({ sections: s.sections.map((x) => {
    const d = DEFAULT_SECTIONS.find((y) => y.id === x.id);
    return d && (x.name !== d.name || x.color !== d.color) ? { ...x, name: d.name, color: d.color } : x;
  }) })),
}));
