import { describe, expect, it } from "vitest";
import type { SectionId } from "@/types";
import { DEFAULT_SECTIONS, SECTION_IDS } from "./sections";

describe("DEFAULT_SECTIONS", () => {
  it("покрывает все пять SectionId без дублей, в порядке §5.3", () => {
    const expected: SectionId[] = ["flowing", "staccato", "chaos", "lyrical", "stillness"];
    expect(SECTION_IDS).toEqual(expected);
    expect(new Set(SECTION_IDS).size).toBe(5);
  });
  it("цвета в формате #RRGGBB", () => {
    for (const s of DEFAULT_SECTIONS) expect(s.color).toMatch(/^#[0-9A-F]{6}$/);
  });
});
