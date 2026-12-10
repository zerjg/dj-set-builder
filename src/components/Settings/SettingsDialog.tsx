import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { commands } from "@/ipc";
import type { AudioDevice } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { useSettingsStore } from "@/store/settings";
import { pushToast } from "@/store/toasts";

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

export interface SettingsDialogProps {
  onClose: () => void;
}

/** CFG-01 (пока только «Аудиовыход»). Остальные настройки — этапы 6–7. */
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
        className="w-96 max-w-[90vw] rounded border border-border bg-panel p-4 shadow-xl"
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
      </div>
    </div>,
    document.body,
  );
}
