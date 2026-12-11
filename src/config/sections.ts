import type { SectionId } from "@/types";

export interface SectionDefaults {
  id: SectionId;
  name: string;
  color: string;
}

/** Секции и цвета по умолчанию (SPEC §5.3), в порядке отображения; номер секции — индекс, с 0. Те же значения — в Rust (`SectionId::DEFAULTS`). */
export const DEFAULT_SECTIONS = [
  { id: "welcome", name: "Welcome", color: "#D97BA6" },
  { id: "opening", name: "Opening", color: "#2BB3A3" },
  { id: "warmUp", name: "Warm-up", color: "#7CB342" },
  { id: "buildUp", name: "Build-up", color: "#F28C28" },
  { id: "peak", name: "Peak", color: "#E0245E" },
  { id: "descent", name: "Descent", color: "#E8B923" },
  { id: "grounding", name: "Grounding", color: "#5B5BD6" },
] as const satisfies readonly SectionDefaults[];

export const SECTION_IDS = DEFAULT_SECTIONS.map((s) => s.id);

// Проверка на уровне типов: DEFAULT_SECTIONS покрывает ровно все SectionId (ошибка компиляции, если нет).
type Assert<T extends true> = T;
type DefaultId = (typeof DEFAULT_SECTIONS)[number]["id"];
export type SectionIdsExhaustive = Assert<[SectionId] extends [DefaultId] ? ([DefaultId] extends [SectionId] ? true : false) : false>;
