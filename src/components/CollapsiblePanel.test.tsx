import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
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
    expect(screen.getByText("содержимое")).toBeVisible();
    const btn = screen.getByRole("button", { name: /Свернуть/ });
    expect(btn).toHaveAttribute("aria-expanded", "true");
    await userEvent.click(btn);
    expect(onToggle).toHaveBeenCalledTimes(1);
  });

  it("свёрнутая: содержимое скрыто, но не размонтировано; клик разворачивает", async () => {
    const onToggle = vi.fn();
    render(
      <CollapsiblePanel title="Кастомный плейлист" side="left" collapsed onToggle={onToggle}>
        <p>содержимое</p>
      </CollapsiblePanel>,
    );
    expect(screen.getByRole("complementary", { name: "Кастомный плейлист" })).toBeInTheDocument();
    expect(screen.getByText("содержимое")).toBeInTheDocument();
    expect(screen.getByText("содержимое")).not.toBeVisible();
    const btn = screen.getByRole("button", { name: /Развернуть/ });
    expect(btn).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(btn);
    expect(onToggle).toHaveBeenCalledTimes(1);
  });

  it("скрытое содержимое недоступно скринридеру и фокусу", () => {
    render(
      <CollapsiblePanel title="П" side="left" collapsed onToggle={() => {}}>
        <button type="button">внутри</button>
      </CollapsiblePanel>,
    );
    expect(screen.queryByRole("button", { name: "внутри" })).not.toBeInTheDocument();
    expect(screen.getByText("внутри").closest("[hidden]")).not.toBeNull();
  });

  it("фокус переходит на новую кнопку после переключения", async () => {
    function Host() {
      const [c, setC] = useState(false);
      return (
        <CollapsiblePanel title="П" side="left" collapsed={c} onToggle={() => setC(!c)}>
          x
        </CollapsiblePanel>
      );
    }
    render(<Host />);
    await userEvent.click(screen.getByRole("button", { name: /Свернуть/ }));
    expect(screen.getByRole("button", { name: /Развернуть/ })).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    expect(screen.getByRole("button", { name: /Свернуть/ })).toHaveFocus();
  });
});
