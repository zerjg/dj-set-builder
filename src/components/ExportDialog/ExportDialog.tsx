import { useState } from "react";
import { Modal } from "@/components/Dialogs/Modal";
import { commands } from "@/ipc";
import type { ExportFormat, ExportReport, ExportRequest, ExportStructure } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { missingTracks, type MissingTrack } from "@/lib/exportChecks";
import { fileManagerName } from "@/lib/platform";
import { refreshTrackStatuses } from "@/lib/session";
import { useLibraryStore } from "@/store/library";
import { useSetStore } from "@/store/set";
import { useSettingsStore } from "@/store/settings";
import { useTracksStore } from "@/store/tracks";

/** EXP-07: подсказка, как открыть плейлисты и что нельзя делать с файлами после экспорта. */
function importHint(request: ExportRequest, manager: string): string[] {
  const files = request.withTracks
    ? request.relativePaths
      ? "Ссылки на копии относительные: папку экспорта можно переносить целиком, вместе с папкой Tracks."
      : "Ссылки на копии абсолютные: не перемещайте папку экспорта, после переноса экспортируйте заново."
    : "Плейлисты ссылаются на исходные файлы: не перемещайте и не переименовывайте их.";
  return [
    `Чтобы открыть сет в DJ-программе, перетащите плейлист или папку с плейлистами секций из ${manager} в её браузер либо выберите файл командой импорта плейлиста.`,
    files,
  ];
}

type Step =
  | { kind: "form" }
  | { kind: "missing"; request: ExportRequest; missing: MissingTrack[] }
  | { kind: "conflicts"; request: ExportRequest; report: ExportReport }
  | { kind: "report"; request: ExportRequest; report: ExportReport };

export function ExportDialog({ onClose }: { onClose: () => void }) {
  const structure = useSettingsStore((s) => s.exportStructure);
  const setStructure = useSettingsStore((s) => s.setExportStructure);
  const [directory, setDirectory] = useState<string | null>(null);
  const [format, setFormat] = useState<ExportFormat>("m3u");
  const [withTracks, setWithTracks] = useState(false);
  const [relativePathsPreference, setRelativePathsPreference] = useState<boolean | null>(null);
  const relativePaths = relativePathsPreference ?? (format === "m3u8");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [step, setStep] = useState<Step>({ kind: "form" });
  const manager = fileManagerName();
  const pick = async () => {
    setBusy(true); setError(null);
    try { const selected = await commands.pickExportDirectory(); if (selected) setDirectory(selected); }
    catch (e) { setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const run = async (request: ExportRequest) => {
    setBusy(true); setError(null);
    try {
      const report = await commands.exportSet(request);
      setStep(report.conflicts.length ? { kind: "conflicts", request, report } : { kind: "report", request, report });
    } catch (e) { setStep({ kind: "form" }); setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const start = async () => {
    if (!directory) return;
    setBusy(true); setError(null);
    let request: ExportRequest;
    let missing: MissingTrack[];
    try {
      useTracksStore.getState().flushTracks();
      // EXP-05: статусы файлов проверяются заново, внешние файлы `notify` не отслеживает.
      await refreshTrackStatuses();
      useTracksStore.getState().flushTracks();
      ({ request, missing } = prepare(directory));
    } catch (e) { setBusy(false); setError(errorMessage(e)); return; }
    if (missing.length) { setBusy(false); setStep({ kind: "missing", request, missing }); }
    else await run(request);
  };
  const prepare = (directory: string) => {
    const { sections, setName } = useSetStore.getState();
    const registry = useTracksStore.getState().tracks;
    const tracks = Object.fromEntries(sections.flatMap((section) => section.entries.flatMap(({ trackId }) => {
      const track = registry[trackId];
      return track ? [[trackId, track] as const] : [];
    })));
    const request: ExportRequest = {
      directory, libraryRoot: useLibraryStore.getState().root, setName, format, structure,
      sections, tracks, overwrite: false, withTracks, relativePaths,
    };
    return { request, missing: missingTracks(sections, registry) };
  };
  const reveal = async () => {
    setError(null);
    try { await commands.exportReveal(); } catch (e) { setError(errorMessage(e)); }
  };
  const errorLine = error && <p role="alert" className="mt-2 text-sm text-red-400">{error}</p>;
  const cancelButton = (label: string) => <button type="button" disabled={busy} onClick={() => { setStep({ kind: "form" }); }} className="rounded border border-border px-3 py-1">{label}</button>;
  return (
    <Modal labelledBy="export-title" onClose={() => { if (!busy) onClose(); }} className="w-[32rem]">
        <div className="mb-4 flex justify-between"><h2 id="export-title" className="font-semibold">Экспорт</h2><button type="button" data-autofocus disabled={busy} onClick={onClose} aria-label="Закрыть">✕</button></div>
        {step.kind === "missing" ? <div>
          <p>Файлы этих треков не найдены. Они не попадут в плейлисты:</p>
          <ul className="my-3 max-h-48 space-y-1 overflow-auto text-sm">{step.missing.map((m) => <li key={m.trackId} className="break-all">{m.name} <span className="text-muted">({m.sections.join(", ")})</span></li>)}</ul>
          <div className="flex gap-2">{cancelButton("Отмена")}<button type="button" disabled={busy} onClick={() => { void run(step.request); }} className="rounded bg-accent px-3 py-1 text-black">Экспортировать без них</button></div>
        </div> : step.kind === "conflicts" ? <div>
          <p>Следующие файлы уже существуют. Перезаписать?</p>
          <ul className="my-3 max-h-40 overflow-auto text-sm">{step.report.conflicts.map((p) => <li key={p} className="break-all">{p}</li>)}</ul>
          <div className="flex gap-2">{cancelButton("Отмена")}<button type="button" disabled={busy} onClick={() => { void run({ ...step.request, overwrite: true }); }} className="rounded bg-accent px-3 py-1 text-black">Перезаписать</button></div>
        </div> : step.kind === "report" ? <div>
          <p>Экспорт завершён. Плейлистов: {step.report.written.length}.</p>
          {step.request.withTracks && <p>Скопировано треков: {step.report.copiedTracks}.</p>}
          <ul className="my-3 max-h-40 overflow-auto text-sm">{step.report.written.map((p) => <li key={p} className="break-all">{p}</li>)}</ul>
          {step.report.skipped > 0 && <p>Пропущено недоступных треков: {step.report.skipped}.</p>}
          {step.report.written.length > 0 && <div className="mt-2 space-y-1 text-sm text-muted">{importHint(step.request, manager).map((line) => <p key={line}>{line}</p>)}</div>}
          {errorLine}
          <div className="mt-4 flex gap-2">
            {step.report.written.length > 0 && <button type="button" onClick={() => { void reveal(); }} className="rounded border border-border px-3 py-1">Показать в {manager}</button>}
            <button type="button" onClick={onClose} className="rounded border border-border px-3 py-1">Готово</button>
          </div>
        </div> : <div className="space-y-4">
          <label className="block">
            Формат
            <select value={format} disabled={busy} onChange={(e) => setFormat(e.target.value as ExportFormat)} className="ml-3 rounded border border-border bg-panel-2 p-1">
              <option value="m3u">M3U (.m3u)</option>
              <option value="m3u8">M3U8 (.m3u8)</option>
            </select>
          </label>
          <label className="block">Структура <select aria-label="Структура" value={structure} onChange={(e) => setStructure(e.target.value as ExportStructure)} className="ml-3 rounded border border-border bg-panel-2 p-1"><option value="full">Весь сет</option><option value="sections">По секциям</option><option value="both">Оба варианта</option></select></label>
          <label className="flex items-center gap-2">
            <input type="checkbox" checked={withTracks} disabled={busy} onChange={(e) => setWithTracks(e.target.checked)} />
            Копировать треки вместе с плейлистом
          </label>
          {withTracks && (
            <label className="ml-5 flex items-center gap-2">
              <input type="checkbox" checked={relativePaths} disabled={busy} onChange={(e) => setRelativePathsPreference(e.target.checked)} />
              Относительные пути для переноса папки
            </label>
          )}
          <div><button type="button" disabled={busy} onClick={() => { void pick(); }} className="rounded border border-border px-3 py-1">Выбрать папку…</button><p className="mt-2 break-all text-sm">{directory ?? "Папка не выбрана"}</p></div>
          {errorLine}
          <button type="button" disabled={!directory || busy} onClick={() => { void start(); }} className="rounded bg-accent px-3 py-1 text-black disabled:opacity-50">{busy ? "Подождите…" : "Экспортировать"}</button>
        </div>}
    </Modal>
  );
}
