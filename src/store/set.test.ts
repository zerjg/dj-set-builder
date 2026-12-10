import { beforeEach, describe, expect, it } from "vitest";
import { useSetStore, createDefaultSections } from "./set";

beforeEach(() => {
  useSetStore.setState({ setName: "Ecstatic Dance 2026-12-10", sections: createDefaultSections() });
});

describe("set store", () => {
  it("пять секций в порядке §5.3", () => {
    const s = useSetStore.getState().sections;
    expect(s.map((x) => [x.id, x.name, x.color])).toEqual([
      ["flowing", "Flowing", "#2BB3A3"],
      ["staccato", "Staccato", "#F28C28"],
      ["chaos", "Chaos", "#E0245E"],
      ["lyrical", "Lyrical", "#E8B923"],
      ["stillness", "Stillness", "#5B5BD6"],
    ]);
    expect(s.every((x) => !x.collapsed && x.entries.length === 0)).toBe(true);
  });

  it("toggleSectionCollapsed меняет только нужную секцию", () => {
    useSetStore.getState().toggleSectionCollapsed("chaos");
    const s = useSetStore.getState().sections;
    expect(s.filter((x) => x.collapsed).map((x) => x.id)).toEqual(["chaos"]);
    useSetStore.getState().toggleSectionCollapsed("chaos");
    expect(useSetStore.getState().sections.some((x) => x.collapsed)).toBe(false);
  });

  it("setSectionCollapsed задаёт значение", () => {
    useSetStore.getState().setSectionCollapsed("lyrical", true);
    useSetStore.getState().setSectionCollapsed("lyrical", true);
    expect(useSetStore.getState().sections[3]?.collapsed).toBe(true);
  });

  it("setSetName: trim, пустое игнорируется", () => {
    useSetStore.getState().setSetName("  Новый сет ");
    expect(useSetStore.getState().setName).toBe("Новый сет");
    useSetStore.getState().setSetName("   ");
    expect(useSetStore.getState().setName).toBe("Новый сет");
  });
});
