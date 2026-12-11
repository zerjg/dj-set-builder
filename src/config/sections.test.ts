import { describe, expect, it } from "vitest";
import type { SectionId } from "@/types";
import { DEFAULT_SECTIONS, SECTION_IDS } from "./sections";

describe("DEFAULT_SECTIONS", () => {
  it("покрывает все семь SectionId без дублей, в порядке §5.3", () => {
    const expected: SectionId[] = ["welcome", "opening", "warmUp", "buildUp", "peak", "descent", "grounding"];
    expect(SECTION_IDS).toEqual(expected);
    expect(new Set(SECTION_IDS).size).toBe(7);
  });
  it("цвета в формате #RRGGBB", () => {
    for (const s of DEFAULT_SECTIONS) expect(s.color).toMatch(/^#[0-9A-F]{6}$/);
  });
});
