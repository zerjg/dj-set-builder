import type { SectionId } from "@/types";

export const SECTION_IDS = ["flowing", "staccato", "chaos", "lyrical", "stillness"] as const;

export interface SectionDefaults {
  id: SectionId;
  name: string;
  color: string;
}

/** Секции и цвета по умолчанию (SPEC §5.3), в порядке отображения. */
export const DEFAULT_SECTIONS: readonly SectionDefaults[] = [
  { id: "flowing", name: "Flowing", color: "#2BB3A3" },
  { id: "staccato", name: "Staccato", color: "#F28C28" },
  { id: "chaos", name: "Chaos", color: "#E0245E" },
  { id: "lyrical", name: "Lyrical", color: "#E8B923" },
  { id: "stillness", name: "Stillness", color: "#5B5BD6" },
];
