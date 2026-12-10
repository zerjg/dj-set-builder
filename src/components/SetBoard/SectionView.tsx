import { entriesDuration } from "@/lib/duration";
import { formatDuration, formatTrackCount } from "@/lib/format";
import type { Section, Track, TrackId } from "@/types";

interface Props {
  section: Section;
  index: number;
  tracks: Record<TrackId, Track>;
  onToggle: () => void;
}

export function SectionView({ section, index, tracks, onToggle }: Props) {
  const { name, color, collapsed, entries } = section;
  return (
    <section className="overflow-hidden rounded-md border border-border bg-panel" style={{ borderLeft: `4px solid ${color}` }}>
      <button
        type="button"
        onClick={onToggle}
        aria-expanded={!collapsed}
        className="flex w-full cursor-pointer items-center gap-2 px-3 py-2 text-left text-sm hover:brightness-125"
        style={{ backgroundColor: `${color}26` }}
      >
        <span aria-hidden className="w-4 text-xs text-muted">
          {collapsed ? "▶" : "▼"}
        </span>
        <span className="font-semibold">{index + 1}</span>
        <span className="font-semibold">{name}</span>
        <span className="text-muted">
          · {formatTrackCount(entries.length)} · {formatDuration(entriesDuration(entries, tracks))}
        </span>
      </button>
      {!collapsed && (
        <div className="p-2">
          {entries.length === 0 && (
            <div className="flex h-14 items-center justify-center rounded border border-dashed border-border text-xs text-muted">
              Перетащите треки сюда
            </div>
          )}
        </div>
      )}
    </section>
  );
}
