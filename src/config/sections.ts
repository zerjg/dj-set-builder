import type { SectionId } from "@/types";

export interface SectionDefaults {
  id: SectionId;
  name: string;
  color: string;
}

/** Секции и цвета по умолчанию (SPEC §5.3), в порядке отображения. */
export const DEFAULT_SECTIONS = [
  { id: "flowing", name: "Flowing", color: "#2BB3A3" },
  { id: "staccato", name: "Staccato", color: "#F28C28" },
  { id: "chaos", name: "Chaos", color: "#E0245E" },
  { id: "lyrical", name: "Lyrical", color: "#E8B923" },
  { id: "stillness", name: "Stillness", color: "#5B5BD6" },
] as const satisfies readonly SectionDefaults[];

export const SECTION_IDS = DEFAULT_SECTIONS.map((s) => s.id);

// Проверка на уровне типов: DEFAULT_SECTIONS покрывает ровно все SectionId (ошибка компиляции, если нет).
type Assert<T extends true> = T;
type DefaultId = (typeof DEFAULT_SECTIONS)[number]["id"];
export type SectionIdsExhaustive = Assert<[SectionId] extends [DefaultId] ? ([DefaultId] extends [SectionId] ? true : false) : false>;
