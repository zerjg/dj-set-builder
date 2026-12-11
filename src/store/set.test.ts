import { beforeEach, describe, expect, it } from "vitest";
import { useSetStore, createDefaultSections } from "./set";

beforeEach(() => {
  useSetStore.setState({ setName: "Ecstatic Dance 2026-12-10", sections: createDefaultSections() });
});

describe("set store", () => {
  it("семь секций в порядке §5.3", () => {
    const s = useSetStore.getState().sections;
    expect(s.map((x) => [x.id, x.name, x.color])).toEqual([
      ["welcome", "Welcome", "#D97BA6"],
      ["opening", "Opening", "#2BB3A3"],
      ["warmUp", "Warm-up", "#7CB342"],
      ["buildUp", "Build-up", "#F28C28"],
      ["peak", "Peak", "#E0245E"],
      ["descent", "Descent", "#E8B923"],
      ["grounding", "Grounding", "#5B5BD6"],
    ]);
    expect(s.every((x) => !x.collapsed && x.entries.length === 0)).toBe(true);
  });

  it("toggleSectionCollapsed меняет только нужную секцию", () => {
    useSetStore.getState().toggleSectionCollapsed("peak");
    const s = useSetStore.getState().sections;
    expect(s.filter((x) => x.collapsed).map((x) => x.id)).toEqual(["peak"]);
    useSetStore.getState().toggleSectionCollapsed("peak");
    expect(useSetStore.getState().sections.some((x) => x.collapsed)).toBe(false);
  });

  it("setSectionCollapsed задаёт значение", () => {
    useSetStore.getState().setSectionCollapsed("peak", true);
    useSetStore.getState().setSectionCollapsed("peak", true);
    expect(useSetStore.getState().sections[4]?.collapsed).toBe(true);
  });

  it("setSetName: trim, пустое игнорируется", () => {
    useSetStore.getState().setSetName("  Новый сет ");
    expect(useSetStore.getState().setName).toBe("Новый сет");
    useSetStore.getState().setSetName("   ");
    expect(useSetStore.getState().setName).toBe("Новый сет");
  });
});
