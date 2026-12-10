import { entriesDuration } from "@/lib/duration";
import { formatDuration, formatTrackCount } from "@/lib/format";
import { ChevronDownIcon, ChevronRightIcon } from "@/components/icons";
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
    <section aria-label={name} className="overflow-hidden rounded-md border border-border bg-panel" style={{ borderLeft: `4px solid ${color}` }}>
      <button
        type="button"
        onClick={onToggle}
        aria-expanded={!collapsed}
        className="flex w-full cursor-pointer items-center gap-2 px-3 py-2 text-left text-sm hover:brightness-125"
        style={{ backgroundColor: `${color}26` }}
      >
        {collapsed ? <ChevronRightIcon className="h-4 w-4 shrink-0 text-muted" /> : <ChevronDownIcon className="h-4 w-4 shrink-0 text-muted" />}
        <span className="shrink-0 font-semibold">{index + 1}</span>
        <span className="min-w-0 truncate font-semibold" title={name}>
          {name}
        </span>
        <span className="shrink-0 text-muted">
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
