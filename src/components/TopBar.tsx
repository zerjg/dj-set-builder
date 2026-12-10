import { useRef, useState } from "react";
import { setTotalDuration } from "@/lib/duration";
import { formatDuration } from "@/lib/format";
import { useSetStore } from "@/store/set";
import type { Track, TrackId } from "@/types";

// TODO этап 2: треки из library store
const NO_TRACKS: Record<TrackId, Track> = {};

function SetNameEditor() {
  const setName = useSetStore((s) => s.setName);
  const setSetName = useSetStore((s) => s.setSetName);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const cancelled = useRef(false);

  const start = () => {
    cancelled.current = false;
    setDraft(setName);
    setEditing(true);
  };
  const finish = () => {
    if (!cancelled.current) setSetName(draft);
    setEditing(false);
  };

  if (editing) {
    return (
      <input
        autoFocus
        aria-label="Название сета"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onFocus={(e) => e.target.select()}
        onBlur={finish}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") {
            cancelled.current = true;
            e.currentTarget.blur();
          }
        }}
        className="w-72 rounded border border-accent bg-panel-2 px-2 py-1 text-sm text-text outline-none"
      />
    );
  }
  return (
    <button
      type="button"
      onClick={start}
      onFocus={start}
      title={setName}
      aria-label={`Название сета: ${setName}. Нажмите, чтобы изменить`}
      className="flex max-w-72 cursor-text items-center gap-2 rounded px-2 py-1 text-sm font-semibold hover:bg-panel-2"
    >
      <span className="truncate">{setName}</span>
      <span aria-hidden className="text-muted">
        ✎
      </span>
    </button>
  );
}

export function TopBar() {
  const sections = useSetStore((s) => s.sections);
  // TODO этап 3: player store / player_set_volume
  const [volume, setVolume] = useState(0.9);
  const total = setTotalDuration(sections, NO_TRACKS);

  return (
    <header className="flex h-12 shrink-0 items-center gap-6 border-b border-border bg-panel px-3">
      <SetNameEditor />
      <div className="text-sm text-muted" title="Общая длительность сета">
        Σ <span className="text-text tabular-nums">{formatDuration(total)}</span>
      </div>
      <div className="ml-auto flex items-center gap-2">
        <span aria-hidden>🔊</span>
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
        disabled
        title="Этап 7"
        aria-label="Экспорт"
        className="rounded border border-border bg-panel-2 px-3 py-1 text-sm text-muted opacity-60"
      >
        Экспорт ▾
      </button>
      <button
        type="button"
        disabled
        title="Этап 6"
        aria-label="Настройки"
        className="rounded border border-border bg-panel-2 px-2 py-1 text-sm text-muted opacity-60"
      >
        ⚙
      </button>
    </header>
  );
}
