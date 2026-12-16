import { useEffect, useRef, useState } from "react";
import { ChevronDownIcon, GearIcon, PencilIcon, VolumeIcon } from "@/components/icons";
import { ExportDialog } from "@/components/ExportDialog/ExportDialog";
import { FileMenu } from "@/components/FileMenu";
import { SettingsDialog } from "@/components/Settings/SettingsDialog";
import { setTotalDuration } from "@/lib/duration";
import { formatDuration } from "@/lib/format";
import { usePlayerStore } from "@/store/player";
import { useSetStore } from "@/store/set";
import { useTracksStore } from "@/store/tracks";

// Одинаковая геометрия поля и кнопки названия: ширина не прыгает при входе в редактирование.
const NAME_BOX = "box-border h-8 w-72 shrink-0 rounded border px-2 text-sm text-text outline-none";

function SetNameEditor() {
  const setName = useSetStore((s) => s.setName);
  const setSetName = useSetStore((s) => s.setSetName);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const done = useRef(true); // редактирование завершено (защита от двойного сохранения Enter + blur)
  const refocus = useRef(false);

  useEffect(() => {
    if (editing) inputRef.current?.focus();
  }, [editing]);

  useEffect(() => {
    if (!editing && refocus.current) {
      refocus.current = false;
      buttonRef.current?.focus();
    }
  }, [editing]);

  const start = () => {
    done.current = false;
    setDraft(setName);
    setEditing(true);
  };
  /** `byKey` — завершено клавишей: возвращаем фокус на кнопку; при blur фокус не трогаем. */
  const finish = (save: boolean, byKey: boolean) => {
    if (done.current) return;
    done.current = true;
    if (save) setSetName(draft);
    refocus.current = byKey;
    setEditing(false);
  };

  if (editing) {
    return (
      <input
        ref={inputRef}
        aria-label="Название сета"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onFocus={(e) => e.target.select()}
        onBlur={() => finish(true, false)}
        onKeyDown={(e) => {
          // WKWebView: compositionend приходит раньше keydown, поэтому isComposing уже false — смотрим keyCode 229.
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") {
            e.preventDefault();
            e.stopPropagation();
            finish(true, true);
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            finish(false, true);
          }
        }}
        className={`${NAME_BOX} border-accent bg-panel-2`}
      />
    );
  }
  return (
    <button
      ref={buttonRef}
      type="button"
      onClick={start}
      title={setName}
      aria-label={`Название сета: ${setName}. Нажмите, чтобы изменить`}
      className={`${NAME_BOX} flex cursor-text items-center gap-2 border-transparent font-semibold hover:bg-panel-2`}
    >
      <span className="min-w-0 flex-1 truncate text-left">{setName}</span>
      <PencilIcon className="h-3.5 w-3.5 shrink-0 text-muted" />
    </button>
  );
}

export function TopBar() {
  const sections = useSetStore((s) => s.sections);
  const volume = usePlayerStore((s) => s.volume);
  const setVolume = usePlayerStore((s) => s.setVolume);
  const [exportOpen, setExportOpen] = useState(false);
  const exportRef = useRef<HTMLButtonElement>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const gearRef = useRef<HTMLButtonElement>(null);
  const closeSettings = () => {
    setSettingsOpen(false);
    gearRef.current?.focus();
  };
  // Селектор возвращает число: пачки тегов, не меняющие сумму, не перерисовывают TopBar.
  const total = useTracksStore((s) => setTotalDuration(sections, s.tracks));

  return (
    <header className="flex h-12 shrink-0 items-center gap-6 border-b border-border bg-panel px-3">
      <FileMenu />
      <SetNameEditor />
      <div className="text-sm text-muted" title="Общая длительность сета">
        Σ <span className="text-text tabular-nums">{formatDuration(total)}</span>
      </div>
      <div className="ml-auto flex items-center gap-2">
        <VolumeIcon className="h-4 w-4 text-muted" />
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={volume}
          onChange={(e) => setVolume(Number(e.target.value))}
          aria-label="Громкость"
          className="w-28 accent-accent"
        />
      </div>
      <button
        type="button"
        ref={exportRef}
        onClick={() => setExportOpen(true)}
        aria-haspopup="dialog"
        aria-label="Экспорт"
        className="flex items-center gap-1 rounded border border-border bg-panel-2 px-3 py-1 text-sm text-text hover:border-accent"
      >
        Экспорт
        <ChevronDownIcon className="h-3.5 w-3.5" />
      </button>
      <button
        ref={gearRef}
        type="button"
        aria-label="Настройки"
        aria-haspopup="dialog"
        title="Настройки"
        onClick={() => setSettingsOpen(true)}
        className="cursor-pointer rounded border border-border bg-panel-2 px-2 py-1 text-sm text-text hover:border-accent"
      >
        <GearIcon />
      </button>
      {exportOpen && <ExportDialog onClose={() => { setExportOpen(false); exportRef.current?.focus(); }} />}
      {settingsOpen && <SettingsDialog onClose={closeSettings} />}
    </header>
  );
}
