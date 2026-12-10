import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import App from "./App";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useUiStore } from "@/store/ui";

beforeEach(() => {
  useSetStore.setState({ setName: "Мой сет", sections: createDefaultSections() });
  useUiStore.setState({
    libraryPanelCollapsed: false,
    playlistPanelCollapsed: false,
    libraryPanelWidth: 320,
    playlistPanelWidth: 320,
  });
});

it("показывает плейлист между сетом и библиотекой и меняет ширину панелей независимо", async () => {
  render(<App />);
  const set = screen.getByRole("main");
  const playlist = screen.getByRole("complementary", { name: "Кастомный плейлист" });
  const library = screen.getByRole("complementary", { name: "Библиотека" });
  expect(set.compareDocumentPosition(playlist) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(playlist.compareDocumentPosition(library) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

  screen.getByRole("separator", { name: "Ширина панели «Кастомный плейлист»" }).focus();
  await userEvent.keyboard("{ArrowLeft}");
  expect(playlist).toHaveStyle({ flexBasis: "336px" });
  expect(library).toHaveStyle({ flexBasis: "320px" });

  screen.getByRole("separator", { name: "Ширина панели «Библиотека»" }).focus();
  await userEvent.keyboard("{Home}");
  expect(library).toHaveStyle({ flexBasis: "220px" });
  expect(playlist).toHaveStyle({ flexBasis: "336px" });
});

describe.each([
  ["Кастомный плейлист"],
  ["Библиотека"],
])("App: %s", (title) => {
  it("сворачивание сохраняет сет и переносит фокус на новую кнопку", async () => {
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
