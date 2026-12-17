import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { commands } from "@/ipc";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useTracksStore } from "@/store/tracks";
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

function seedSet(status: "ok" | "missing") {
  const sections = createDefaultSections();
  sections[1]!.entries = [{ entryId: "1", trackId: "/m/a.mp3" }];
  useSetStore.setState({ setName: "Сет", sections });
  useTracksStore.setState({ tracks: { "/m/a.mp3": {
    id: "/m/a.mp3", path: "/m/a.mp3", size: 1, mtime: 1, source: "library", title: "Песня", artist: null,
    duration: null, bpm: null, key: null, status,
  } } });
}

describe("EXP-05: пропавшие файлы", () => {
  afterEach(() => { useSetStore.setState({ sections: createDefaultSections() }); useTracksStore.setState({ tracks: {} }); });

  it("перед экспортом заново проверяет файлы и показывает список; «Отмена» ничего не пишет", async () => {
    seedSet("ok");
    const check = vi.spyOn(commands, "checkTracks").mockResolvedValue(["missing"]);
    vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
    const exportSet = vi.spyOn(commands, "exportSet");
    render(<ExportDialog onClose={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
    await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
    expect(check).toHaveBeenCalledWith(["/m/a.mp3"]);
    expect(await screen.findByText(/Файлы этих треков не найдены/)).toBeInTheDocument();
    expect(screen.getByText("Песня")).toBeInTheDocument();
    expect(screen.getByText("(1 Opening)")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Отмена" }));
    expect(screen.getByRole("button", { name: "Экспортировать" })).toBeInTheDocument();
    expect(exportSet).not.toHaveBeenCalled();
  });

  it("«Экспортировать без них» запускает экспорт", async () => {
    seedSet("missing");
    vi.spyOn(commands, "checkTracks").mockResolvedValue(["missing"]);
    vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
    const exportSet = vi.spyOn(commands, "exportSet").mockResolvedValue({ written: ["/export/Сет.m3u"], conflicts: [], skipped: 1, copiedTracks: 0 });
    render(<ExportDialog onClose={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
    await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
    await userEvent.click(await screen.findByRole("button", { name: "Экспортировать без них" }));
    expect(exportSet).toHaveBeenCalledTimes(1);
    expect(await screen.findByText(/Экспорт завершён/)).toBeInTheDocument();
  });

  it("без пропавших файлов экспорт идёт сразу", async () => {
    seedSet("ok");
    vi.spyOn(commands, "checkTracks").mockResolvedValue(["ok"]);
    vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
    const exportSet = vi.spyOn(commands, "exportSet").mockResolvedValue({ written: ["/export/Сет.m3u"], conflicts: [], skipped: 0, copiedTracks: 0 });
    render(<ExportDialog onClose={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
    await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
    expect(await screen.findByText(/Экспорт завершён/)).toBeInTheDocument();
    expect(exportSet).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/Пропущено/)).not.toBeInTheDocument();
  });
});

describe("EXP-07: отчёт", () => {
  it("кнопка показывает результат в файловом менеджере, подсказка зависит от режима", async () => {
    vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
    vi.spyOn(commands, "exportSet").mockResolvedValue({ written: ["/export/Сет.m3u"], conflicts: [], skipped: 0, copiedTracks: 0 });
    const reveal = vi.spyOn(commands, "exportReveal").mockResolvedValue(null);
    render(<ExportDialog onClose={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
    await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
    expect(await screen.findByText(/командой импорта плейлиста/)).toBeInTheDocument();
    expect(screen.getByText(/ссылаются на исходные файлы/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /^Показать в (Finder|Explorer)$/ }));
    expect(reveal).toHaveBeenCalledTimes(1);
  });

  it("ошибку показа выводит в отчёте; для переносимой папки — своя подсказка", async () => {
    vi.spyOn(commands, "pickExportDirectory").mockResolvedValue("/export");
    vi.spyOn(commands, "exportSet").mockResolvedValue({ written: ["/export/Сет - x/Весь сет.m3u8"], conflicts: [], skipped: 0, copiedTracks: 1 });
    vi.spyOn(commands, "exportReveal").mockRejectedValue({ code: "notFound", message: "Файлы экспорта не найдены" });
    render(<ExportDialog onClose={vi.fn()} />);
    await userEvent.selectOptions(screen.getByRole("combobox", { name: "Формат" }), "m3u8");
    await userEvent.click(screen.getByRole("checkbox", { name: /Копировать треки/ }));
    await userEvent.click(screen.getByRole("button", { name: /Выбрать папку/ }));
    await userEvent.click(screen.getByRole("button", { name: "Экспортировать" }));
    expect(await screen.findByText(/можно переносить целиком/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /^Показать в/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Файлы экспорта не найдены");
  });
});
