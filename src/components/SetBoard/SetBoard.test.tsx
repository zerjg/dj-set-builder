import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useSelectionStore } from "@/store/selection";
import { createDefaultSections, useSetStore } from "@/store/set";
import { SetBoard } from "./SetBoard";

beforeEach(() => {
  useSetStore.setState({ setName: "Мой сет", sections: createDefaultSections() });
});

const EXPECTED = [
  ["Welcome", "#D97BA6"],
  ["Opening", "#2BB3A3"],
  ["Warm-up", "#7CB342"],
  ["Build-up", "#F28C28"],
  ["Peak", "#E0245E"],
  ["Descent", "#E8B923"],
  ["Grounding", "#5B5BD6"],
] as const;

const rgb = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `rgb(${n >> 16}, ${(n >> 8) & 255}, ${n & 255})`;
};

describe("SetBoard", () => {
  it("семь секций в порядке §5.3: номер с 0, имя, цвет полосы", () => {
    render(<SetBoard />);
    const sections = screen.getAllByRole("region");
    expect(sections).toHaveLength(7);
    sections.forEach((el, i) => {
      const [name, color] = EXPECTED[i]!;
      expect(within(el).getByText(String(i))).toBeInTheDocument();
      expect(within(el).getByText(name)).toBeInTheDocument();
      expect(el).toHaveStyle({ borderLeftColor: rgb(color) });
    });
  });

  it("заголовок содержит «0 треков» и 0:00", () => {
    render(<SetBoard />);
    const header = screen.getByRole("button", { name: /Opening/ });
    expect(header).toHaveTextContent("0 треков");
    expect(header).toHaveTextContent("0:00");
    expect(header).toHaveAttribute("aria-expanded", "true");
  });

  it("клик сворачивает только свою секцию", async () => {
    render(<SetBoard />);
    expect(screen.getAllByText("Перетащите треки сюда")).toHaveLength(7);
    const header = screen.getByRole("button", { name: /Peak/ });
    await userEvent.click(header);
    expect(header).toHaveAttribute("aria-expanded", "false");
    expect(screen.getAllByText("Перетащите треки сюда")).toHaveLength(6);
    for (const name of ["Welcome", "Opening", "Warm-up", "Build-up", "Descent", "Grounding"]) {
      expect(screen.getByRole("button", { name: new RegExp(name) })).toHaveAttribute("aria-expanded", "true");
    }
  });

  it("TRK-09: клик по названию выделяет строку", async () => {
    useSetStore.getState().insertTracks("opening", ["/m/Трек.mp3"]);
    render(<SetBoard />);
    await userEvent.click(screen.getByText("Трек"));
    const entryId = useSetStore.getState().sections[1]?.entries[0]?.entryId;
    expect(useSelectionStore.getState().selected).toEqual({ list: "set", entryId });
    expect(document.querySelector("[data-selected]")).not.toBeNull();
  });
});
