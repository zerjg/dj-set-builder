import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { commands } from "@/ipc";
import type { ExportFormat, ExportReport, ExportRequest, ExportStructure } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { useLibraryStore } from "@/store/library";
import { useSetStore } from "@/store/set";
import { useSettingsStore } from "@/store/settings";
import { useTracksStore } from "@/store/tracks";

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
  const [report, setReport] = useState<ExportReport | null>(null);
  const [pending, setPending] = useState<ExportRequest | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => { closeRef.current?.focus(); }, []);
  const pick = async () => {
    setBusy(true); setError(null);
    try { const selected = await commands.pickExportDirectory(); if (selected) setDirectory(selected); }
    catch (e) { setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const run = async (request: ExportRequest) => {
    setBusy(true); setError(null);
    try {
      const result = await commands.exportSet(request);
      if (result.conflicts.length) { setReport(result); setPending(request); }
      else { setPending(null); setReport(result); }
    } catch (e) { setPending(null); setReport(null); setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const start = () => {
    if (!directory) return;
    useTracksStore.getState().flushTracks();
    const { sections, setName } = useSetStore.getState();
    const registry = useTracksStore.getState().tracks;
    const tracks = Object.fromEntries(sections.flatMap((section) => section.entries.flatMap(({ trackId }) => {
      const track = registry[trackId];
      return track ? [[trackId, track] as const] : [];
    })));
    void run({
      directory, libraryRoot: useLibraryStore.getState().root, setName, format, structure,
      sections, tracks, overwrite: false, withTracks, relativePaths,
    });
  };
  return createPortal(
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/50">
      {/* eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions */}
      <div ref={dialogRef} role="dialog" aria-modal="true" aria-labelledby="export-title" className="w-[32rem] max-w-[90vw] rounded border border-border bg-panel p-4 shadow-xl"
        onKeyDown={(e) => {
          if (e.key === "Escape" && !busy) { e.stopPropagation(); onClose(); }
          if (e.key === "Tab") {
            const items = [...(dialogRef.current?.querySelectorAll<HTMLElement>('button:not(:disabled), select:not(:disabled), input:not(:disabled)') ?? [])];
            if (e.shiftKey && document.activeElement === items[0]) { e.preventDefault(); items.at(-1)?.focus(); }
            else if (!e.shiftKey && document.activeElement === items.at(-1)) { e.preventDefault(); items[0]?.focus(); }
          }
        }}>
        <div className="mb-4 flex justify-between"><h2 id="export-title" className="font-semibold">Экспорт</h2><button ref={closeRef} type="button" disabled={busy} onClick={onClose} aria-label="Закрыть">✕</button></div>
        {pending && report ? <div>
          <p>Следующие файлы уже существуют. Перезаписать?</p>
          <ul className="my-3 max-h-40 overflow-auto text-sm">{report.conflicts.map((p) => <li key={p} className="break-all">{p}</li>)}</ul>
          <div className="flex gap-2"><button type="button" disabled={busy} onClick={() => { setPending(null); setReport(null); }} className="rounded border border-border px-3 py-1">Отмена</button><button type="button" disabled={busy} onClick={() => { void run({ ...pending, overwrite: true }); }} className="rounded bg-accent px-3 py-1 text-black">Перезаписать</button></div>
        </div> : report ? <div>
          <p>Экспорт завершён. Плейлистов: {report.written.length}.</p>
          {withTracks && <p>Скопировано треков: {report.copiedTracks}.</p>}
          <ul className="my-3 max-h-40 overflow-auto text-sm">{report.written.map((p) => <li key={p} className="break-all">{p}</li>)}</ul>
          <p>Пропущено недоступных треков: {report.skipped}.</p>
          <p className="mt-2 text-sm text-muted">Откройте плейлисты в вашей DJ-программе.</p>
          <button type="button" onClick={onClose} className="mt-4 rounded border border-border px-3 py-1">Готово</button>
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
          {error && <p role="alert" className="text-sm text-red-400">{error}</p>}
          <button type="button" disabled={!directory || busy} onClick={start} className="rounded bg-accent px-3 py-1 text-black disabled:opacity-50">{busy ? "Подождите…" : "Экспортировать"}</button>
        </div>}
      </div>
    </div>, document.body,
  );
}
