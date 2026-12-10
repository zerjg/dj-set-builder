import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { CollapsiblePanel } from "./CollapsiblePanel";

describe("CollapsiblePanel", () => {
  it("развёрнутая: заголовок, содержимое, кнопка сворачивания", async () => {
    const onToggle = vi.fn();
    render(
      <CollapsiblePanel title="Библиотека" side="right" collapsed={false} onToggle={onToggle}>
        <p>содержимое</p>
      </CollapsiblePanel>,
    );
    expect(screen.getByText("содержимое")).toBeTruthy();
    const btn = screen.getByRole("button", { name: /Свернуть/ });
    expect(btn.getAttribute("aria-expanded")).toBe("true");
    await userEvent.click(btn);
    expect(onToggle).toHaveBeenCalledTimes(1);
  });

  it("свёрнутая: содержимого нет, клик разворачивает", async () => {
    const onToggle = vi.fn();
    render(
      <CollapsiblePanel title="Кастомный плейлист" side="left" collapsed onToggle={onToggle}>
        <p>содержимое</p>
      </CollapsiblePanel>,
    );
    expect(screen.queryByText("содержимое")).toBeNull();
    const btn = screen.getByRole("button", { name: /Развернуть/ });
    expect(btn.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(btn);
    expect(onToggle).toHaveBeenCalledTimes(1);
  });
});
