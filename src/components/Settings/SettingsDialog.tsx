import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { commands } from "@/ipc";
import type { AudioDevice, ExportStructure } from "@/ipc";
import { revealSessionFile } from "@/lib/session";
import { errorMessage } from "@/lib/errors";
import { useSetStore } from "@/store/set";
import { useSettingsStore } from "@/store/settings";
import { pushToast } from "@/store/toasts";
import type { Section } from "@/types";

const FOCUSABLE = 'button, input, select, [tabindex]:not([tabindex="-1"])';

/** Табличные остановки Tab: из группы радио — только отмеченная (или первая, если отмеченной нет). */
function tabStops(root: HTMLElement): HTMLElement[] {
  const all = [...root.querySelectorAll<HTMLElement>(FOCUSABLE)];
  return all.filter((el) => {
    if (!(el instanceof HTMLInputElement) || el.type !== "radio" || !el.name) return true;
    const group = all.filter(
      (o): o is HTMLInputElement => o instanceof HTMLInputElement && o.type === "radio" && o.name === el.name,
    );
    return el === (group.find((o) => o.checked) ?? group[0]);
  });
}

/** SET-09: название секции. Непустое значение применяется сразу; пустое при уходе фокуса возвращается к прежнему. */
function SectionNameInput({ section, index }: { section: Section; index: number }) {
  const rename = useSetStore((s) => s.renameSection);
  const [draft, setDraft] = useState(section.name);
  const [focused, setFocused] = useState(false);
  return (
    <input
      type="text"
      aria-label={`Название секции ${index}`}
      value={focused ? draft : section.name}
      onFocus={() => {
        setDraft(section.name);
        setFocused(true);
      }}
      onChange={(e) => {
        setDraft(e.target.value);
        rename(section.id, e.target.value);
      }}
      onBlur={() => setFocused(false)}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          e.currentTarget.blur();
        }
      }}
      className="min-w-0 flex-1 rounded border border-border bg-panel-2 px-2 py-1 text-sm outline-none focus:border-accent"
    />
  );
}

/** SET-09, CFG-02: названия и цвета секций, сброс по умолчанию. */
function SectionsSettings() {
  const sections = useSetStore((s) => s.sections);
  const setColor = useSetStore((s) => s.setSectionColor);
  const reset = useSetStore((s) => s.resetSectionAppearance);
  return (
    <fieldset className="mt-4 flex flex-col gap-1">
      <legend className="mb-1 text-sm text-muted">Секции</legend>
      {sections.map((section, i) => (
        <div key={section.id} className="flex items-center gap-2">
          <span className="w-4 shrink-0 text-right text-sm tabular-nums text-muted">{i}</span>
          <input
            type="color"
            aria-label={`Цвет секции ${i}`}
            value={section.color.toLowerCase()}
            onChange={(e) => setColor(section.id, e.target.value)}
            className="h-7 w-9 shrink-0 cursor-pointer rounded border border-border bg-panel-2 p-0.5"
          />
          <SectionNameInput section={section} index={i} />
        </div>
      ))}
      <button
        type="button"
        onClick={reset}
        className="mt-2 self-start cursor-pointer rounded border border-border bg-panel-2 px-2 py-1 text-sm hover:border-accent"
      >
        Сбросить по умолчанию
      </button>
    </fieldset>
  );
}

/** CFG-03, CFG-04: структура экспорта по умолчанию, файл сессии, кэш дорожек. */
function OtherSettings() {
  const structure = useSettingsStore((s) => s.exportStructure);
  const setStructure = useSettingsStore((s) => s.setExportStructure);
  const [clearing, setClearing] = useState(false);
  const clearCache = async () => {
    setClearing(true);
    try {
      await commands.clearPeaksCache();
      pushToast({ message: "Кэш дорожек очищен" });
    } catch (e) {
      pushToast({ kind: "error", message: errorMessage(e, "Не удалось очистить кэш дорожек") });
    } finally {
      setClearing(false);
    }
  };
  return (
    <div className="mt-4 flex flex-col gap-2 text-sm">
      <label className="flex items-center gap-2">
        <span className="text-muted">Структура экспорта</span>
        <select
          value={structure}
          onChange={(e) => setStructure(e.target.value as ExportStructure)}
          className="rounded border border-border bg-panel-2 p-1"
        >
          <option value="full">Весь сет</option>
          <option value="sections">По секциям</option>
          <option value="both">Оба варианта</option>
        </select>
      </label>
      <div className="flex flex-wrap gap-3">
        <button type="button" onClick={() => void revealSessionFile()} className="cursor-pointer text-accent hover:underline">
          Показать файл сессии
        </button>
        <button type="button" disabled={clearing} onClick={() => void clearCache()} className="cursor-pointer text-accent hover:underline disabled:cursor-default disabled:opacity-50">
          Очистить кэш дорожек
        </button>
      </div>
    </div>
  );
}

export interface SettingsDialogProps {
  onClose: () => void;
}

/** CFG-01…04. */
export function SettingsDialog({ onClose }: SettingsDialogProps) {
  const audioDevice = useSettingsStore((s) => s.audioDevice);
  const selectAudioDevice = useSettingsStore((s) => s.selectAudioDevice);
  const [devices, setDevices] = useState<AudioDevice[] | null>(null);
  const [failed, setFailed] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let cancelled = false;
    commands.listAudioDevices().then(
      (list) => {
        if (!cancelled) setDevices(list);
      },
      (e: unknown) => {
        if (cancelled) return;
        setFailed(true);
        pushToast({ kind: "error", message: errorMessage(e, "Не удалось получить список аудиоустройств") });
      },
    );
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    closeRef.current?.focus();
  }, []);

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "Tab") {
      const items = dialogRef.current ? tabStops(dialogRef.current) : [];
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  };

  const options: Array<{ value: string | null; label: string; note?: string }> = [
    { value: null, label: "Системный по умолчанию" },
    ...(devices ?? []).map((d) => ({ value: d.name, label: d.name, note: d.isDefault ? "системное" : undefined })),
  ];

  const checkedIdx = options.findIndex((o) => o.value === audioDevice);

  return createPortal(
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/50">
      {/* eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions */}
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
        onKeyDown={onKeyDown}
        className="max-h-[90vh] w-96 max-w-[90vw] overflow-y-auto rounded border border-border bg-panel p-4 shadow-xl"
      >
        <div className="mb-3 flex items-center justify-between">
          <h2 id="settings-title" className="text-base font-semibold">
            Настройки
          </h2>
          <button
            ref={closeRef}
            type="button"
            onClick={onClose}
            className="cursor-pointer rounded border border-border bg-panel-2 px-2 py-1 text-sm hover:border-accent"
          >
            Закрыть
          </button>
        </div>
        <fieldset className="flex flex-col gap-1">
          <legend className="mb-1 text-sm text-muted">Аудиовыход</legend>
          {devices === null && !failed && <p className="text-sm text-muted">Загрузка…</p>}
          {(devices !== null || failed) &&
            options.map((o, i) => (
              <label key={o.value ?? "__default"} className="flex cursor-pointer items-center gap-2 text-sm">
                <input
                  type="radio"
                  name="audio-device"
                  checked={audioDevice === o.value}
                  // Одна остановка Tab на группу: отмеченная, а без отмеченной — первая (как в `tabStops`).
                  tabIndex={(checkedIdx === -1 ? i === 0 : i === checkedIdx) ? 0 : -1}
                  onChange={() => {
                    void selectAudioDevice(o.value);
                  }}
                  className="accent-accent"
                />
                <span className="min-w-0 flex-1 truncate">{o.label}</span>
                {o.note && <span className="text-xs text-muted">{o.note}</span>}
              </label>
            ))}
        </fieldset>
        <SectionsSettings />
        <OtherSettings />
      </div>
    </div>,
    document.body,
  );
}
