import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TopBar } from "@/components/TopBar";
import { commands } from "@/ipc";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useSettingsStore } from "@/store/settings";

vi.mock("@/ipc", () => ({
  commands: { listAudioDevices: vi.fn(), setAudioDevice: vi.fn(), playerSetVolume: vi.fn(() => Promise.resolve(null)) },
  events: {},
}));

beforeEach(() => {
  vi.mocked(commands.listAudioDevices).mockResolvedValue([
    { name: "Built-in", isDefault: true },
    { name: "USB DAC", isDefault: false },
  ]);
  vi.mocked(commands.setAudioDevice).mockReset();
  vi.mocked(commands.setAudioDevice).mockResolvedValue(null);
  useSettingsStore.setState({ audioDevice: null });
  useSetStore.setState({ sections: createDefaultSections() });
});

describe("SettingsDialog", () => {
  it("открытие, список, выбор, Esc и возврат фокуса", async () => {
    render(<TopBar />);
    const gear = screen.getByRole("button", { name: "Настройки" });
    await userEvent.click(gear);
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
    expect(await screen.findByRole("radio", { name: "Системный по умолчанию" })).toBeChecked();
    await userEvent.click(await screen.findByRole("radio", { name: /USB DAC/ }));
    expect(commands.setAudioDevice).toHaveBeenCalledWith("USB DAC");
    expect(await screen.findByRole("radio", { name: /USB DAC/ })).toBeChecked();
    await userEvent.click(screen.getByRole("radio", { name: "Системный по умолчанию" }));
    expect(commands.setAudioDevice).toHaveBeenLastCalledWith(null);
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(gear).toHaveFocus();
  });

  it("ловушка фокуса: Tab с последнего элемента возвращает в диалог", async () => {
    render(<TopBar />);
    await userEvent.click(screen.getByRole("button", { name: "Настройки" }));
    const checked = await screen.findByRole("radio", { name: "Системный по умолчанию" });
    await screen.findByRole("radio", { name: /USB DAC/ });
    checked.focus();
    await userEvent.tab();
    expect(screen.getByLabelText("Цвет секции 0")).toHaveFocus();
    const reset = screen.getByRole("button", { name: "Сбросить по умолчанию" });
    reset.focus();
    await userEvent.tab();
    expect(screen.getByRole("button", { name: "Закрыть" })).toHaveFocus();
    await userEvent.tab({ shift: true });
    expect(reset).toHaveFocus();
  });

  it("SET-09: название секции меняется сразу, пустое не принимается, сброс по умолчанию", async () => {
    render(<TopBar />);
    await userEvent.click(screen.getByRole("button", { name: "Настройки" }));
    const name = screen.getByRole("textbox", { name: "Название секции 4" });
    await userEvent.clear(name);
    expect(useSetStore.getState().sections[4]?.name).toBe("Peak");
    await userEvent.type(name, "Пик{Enter}");
    expect(useSetStore.getState().sections[4]?.name).toBe("Пик");
    await userEvent.clear(screen.getByRole("textbox", { name: "Название секции 0" }));
    await userEvent.tab();
    expect(screen.getByRole("textbox", { name: "Название секции 0" })).toHaveValue("Welcome");
    await userEvent.click(screen.getByRole("button", { name: "Сбросить по умолчанию" }));
    expect(useSetStore.getState().sections[4]?.name).toBe("Peak");
    expect(name).toHaveValue("Peak");
  });
});
