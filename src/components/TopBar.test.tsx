import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { createDefaultSections, useSetStore } from "@/store/set";
import { TopBar } from "./TopBar";

beforeEach(() => {
  useSetStore.setState({ setName: "Мой сет", sections: createDefaultSections() });
});

const startEdit = async () => {
  await userEvent.click(screen.getByTitle("Мой сет"));
  return screen.getByRole("textbox", { name: "Название сета" });
};

describe("TopBar", () => {
  it("показывает 0:00", () => {
    render(<TopBar />);
    expect(screen.getByText("0:00")).toBeTruthy();
  });

  it("Enter сохраняет с trim", async () => {
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "  Новый  {Enter}");
    expect(useSetStore.getState().setName).toBe("Новый");
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("Esc отменяет", async () => {
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "Другое{Escape}");
    expect(useSetStore.getState().setName).toBe("Мой сет");
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("пустое значение не сохраняется", async () => {
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "{Enter}");
    expect(useSetStore.getState().setName).toBe("Мой сет");
  });
});
