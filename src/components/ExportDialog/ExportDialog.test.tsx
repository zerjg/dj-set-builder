import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { commands } from "@/ipc";
import { ExportDialog } from "./ExportDialog";

afterEach(() => vi.restoreAllMocks());

it("запрашивает подтверждение перед перезаписью и показывает отчёт", async () => {
  vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
  const exportSet = vi.spyOn(commands, "exportSet")
    .mockResolvedValueOnce({ written: [], conflicts: ["/export/Сет.m3u"], skipped: 1, copiedTracks: 0 })
    .mockResolvedValueOnce({ written: ["/export/Сет.m3u"], conflicts: [], skipped: 1, copiedTracks: 0 });
  render(<ExportDialog onClose={vi.fn()} />);
  await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
  await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
  expect(await screen.findByText(/Перезаписать\?/)).toBeInTheDocument();
  expect(exportSet.mock.calls[0]?.[0].format).toBe("m3u");
  expect(exportSet.mock.calls[0]?.[0].overwrite).toBe(false);
  await userEvent.click(screen.getByRole("button", { name: "Перезаписать" }));
  expect(await screen.findByText(/Пропущено недоступных треков: 1/)).toBeInTheDocument();
  expect(exportSet.mock.calls[1]?.[0].overwrite).toBe(true);
});

it("показывает ошибку перезаписи вместо старого отчёта", async () => {
  vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
  vi.spyOn(commands, "exportSet")
    .mockResolvedValueOnce({ written: [], conflicts: ["/export/Сет.m3u"], skipped: 0, copiedTracks: 0 })
    .mockRejectedValueOnce(new Error("Ошибка записи"));
  render(<ExportDialog onClose={vi.fn()} />);
  await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
  await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
  await userEvent.click(await screen.findByRole("button", { name: "Перезаписать" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Ошибка записи");
  expect(screen.queryByText(/Экспорт завершён/)).not.toBeInTheDocument();
});

it("передаёт выбранный M3U8 и флаг копирования, показывает количество копий", async () => {
  vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
  const exportSet = vi.spyOn(commands, "exportSet").mockResolvedValue({
    written: ["/export/Сет - test/Весь сет.m3u8"],
    conflicts: [],
    skipped: 0,
    copiedTracks: 3,
  });
  render(<ExportDialog onClose={vi.fn()} />);
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "Формат" }), "m3u8");
  await userEvent.click(screen.getByRole("checkbox", { name: /Копировать треки/ }));
  await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
  await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
  expect(exportSet.mock.calls[0]?.[0].withTracks).toBe(true);
  expect(exportSet.mock.calls[0]?.[0].format).toBe("m3u8");
  expect(exportSet.mock.calls[0]?.[0].relativePaths).toBe(true);
  expect(await screen.findByText("Скопировано треков: 3.")).toBeInTheDocument();
});

it("по умолчанию использует абсолютные пути в M3U с копиями", async () => {
  vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
  const exportSet = vi.spyOn(commands, "exportSet").mockResolvedValue({
    written: ["/export/Сет - test/Весь сет.m3u"], conflicts: [], skipped: 0, copiedTracks: 2,
  });
  render(<ExportDialog onClose={vi.fn()} />);
  await userEvent.click(screen.getByRole("checkbox", { name: /Копировать треки/ }));
  expect(screen.getByRole("checkbox", { name: /Относительные пути/ })).not.toBeChecked();
  await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
  await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
  expect(exportSet.mock.calls[0]?.[0]).toMatchObject({ format: "m3u", withTracks: true, relativePaths: false });
});
