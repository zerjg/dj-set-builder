import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FileMenu } from "./FileMenu";

const reveal = vi.fn(() => Promise.resolve());
vi.mock("@/lib/session", () => ({
  saveSessionCopy: vi.fn(() => Promise.resolve()),
  importSession: vi.fn(() => Promise.resolve()),
  revealSessionFile: () => reveal(),
}));

describe("FileMenu (SES-07)", () => {
  it("три пункта, стрелки, Esc возвращает фокус, выбор пункта выполняет действие", async () => {
    render(<FileMenu />);
    const button = screen.getByRole("button", { name: "Файл" });
    await userEvent.click(button);
    const items = screen.getAllByRole("menuitem");
    expect(items.map((i) => i.textContent)).toEqual(["Сохранить копию сессии…", "Загрузить сессию из файла…", "Показать файл сессии"]);
    expect(items[0]).toHaveFocus();
    await userEvent.keyboard("{ArrowUp}");
    expect(items[2]).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(button).toHaveFocus();
    await userEvent.click(button);
    await userEvent.click(screen.getByRole("menuitem", { name: "Показать файл сессии" }));
    expect(reveal).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("menu")).toBeNull();
  });
});
