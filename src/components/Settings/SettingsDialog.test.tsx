import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TopBar } from "@/components/TopBar";
import { commands } from "@/ipc";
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
    expect(screen.getByRole("button", { name: "Закрыть" })).toHaveFocus();
    await userEvent.tab({ shift: true });
    expect(checked).toHaveFocus();
  });
});
