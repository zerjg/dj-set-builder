import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import App from "./App";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useUiStore } from "@/store/ui";

beforeEach(() => {
  useSetStore.setState({ setName: "Мой сет", sections: createDefaultSections() });
  useUiStore.setState({ libraryPanelCollapsed: false, playlistPanelCollapsed: false });
});

describe.each([
  ["левая", "Кастомный плейлист"],
  ["правая", "Библиотека"],
])("App: %s панель", (_side, title) => {
  it("сворачивание: полоса с названием, центр на месте, фокус на новой кнопке", async () => {
    render(<App />);
    await userEvent.click(screen.getByRole("button", { name: `Свернуть панель «${title}»` }));
    const strip = screen.getByRole("button", { name: `Развернуть панель «${title}»` });
    expect(strip).toHaveTextContent(title);
    expect(strip).toHaveFocus();
    expect(screen.getByRole("main")).toBeInTheDocument();
    expect(screen.getAllByRole("region")).toHaveLength(5);

    await userEvent.click(strip);
    const back = screen.getByRole("button", { name: `Свернуть панель «${title}»` });
    expect(back).toHaveFocus();
    expect(screen.getByRole("main")).toBeInTheDocument();
  });
});
