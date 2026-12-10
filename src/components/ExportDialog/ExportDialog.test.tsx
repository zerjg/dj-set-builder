import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { commands } from "@/ipc";
import { ExportDialog } from "./ExportDialog";

afterEach(() => vi.restoreAllMocks());

it("запрашивает подтверждение перед перезаписью и показывает отчёт", async () => {
  vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
  const exportSet = vi.spyOn(commands, "exportSet")
    .mockResolvedValueOnce({ written: [], conflicts: ["/export/Сет.m3u8"], skipped: 1 })
    .mockResolvedValueOnce({ written: ["/export/Сет.m3u8"], conflicts: [], skipped: 1 });
  render(<ExportDialog onClose={vi.fn()} />);
  await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
  await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
  expect(await screen.findByText(/Перезаписать\?/)).toBeInTheDocument();
  expect(exportSet.mock.calls[0]?.[0].overwrite).toBe(false);
  await userEvent.click(screen.getByRole("button", { name: "Перезаписать" }));
  expect(await screen.findByText(/Пропущено недоступных треков: 1/)).toBeInTheDocument();
  expect(exportSet.mock.calls[1]?.[0].overwrite).toBe(true);
});

it("показывает ошибку перезаписи вместо старого отчёта", async () => {
  vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
  vi.spyOn(commands, "exportSet")
    .mockResolvedValueOnce({ written: [], conflicts: ["/export/Сет.m3u8"], skipped: 0 })
    .mockRejectedValueOnce(new Error("Ошибка записи"));
  render(<ExportDialog onClose={vi.fn()} />);
  await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
  await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
  await userEvent.click(await screen.findByRole("button", { name: "Перезаписать" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Ошибка записи");
  expect(screen.queryByText(/Экспорт завершён/)).not.toBeInTheDocument();
});
