import { DropZone } from "@/components/DragDrop/DragDrop";
import { TrackRow } from "@/components/TrackRow";
import { removeEntry } from "@/lib/entryActions";
import { trackDisplayName } from "@/lib/trackDisplay";
import { useSelectionStore } from "@/store/selection";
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
  const selected = useSelectionStore((s) => (s.selected?.list === "set" ? s.selected.entryId : null));
  const select = useSelectionStore((s) => s.select);
  return (
    <section aria-label={name} className="overflow-hidden rounded-md border border-border bg-panel" style={{ borderLeft: `4px solid ${color}` }}>
      <DropZone id={`section-header:${section.id}`} data={{ kind: "section", section: section.id }}><button
        type="button"
        onClick={onToggle}
        aria-expanded={!collapsed}
        className="flex w-full cursor-pointer items-center gap-2 px-3 py-2 text-left text-sm hover:brightness-125"
        style={{ backgroundColor: `${color}26` }}
      >
        {collapsed ? <ChevronRightIcon className="h-4 w-4 shrink-0 text-muted" /> : <ChevronDownIcon className="h-4 w-4 shrink-0 text-muted" />}
        <span className="shrink-0 font-semibold">{index}</span>
        <span className="min-w-0 truncate font-semibold" title={name}>
          {name}
        </span>
        <span className="shrink-0 text-muted">
          · {formatTrackCount(entries.length)} · {formatDuration(entriesDuration(entries, tracks))}
        </span>
      </button></DropZone>
      {!collapsed && (
        <DropZone id={`section:${section.id}`} data={{ kind: "section", section: section.id }} className="p-2 min-h-14">
          {entries.length === 0 && (
            <div className="flex h-14 items-center justify-center rounded border border-dashed border-border text-xs text-muted">
              Перетащите треки сюда
            </div>
          )}
          {entries.map((entry, entryIndex) => <div key={entry.entryId}>
            <DropZone id={`section-insert:${entry.entryId}`} data={{ kind: "section", section: section.id, index: entryIndex }} className="border-t-2 border-transparent">
            <TrackRow id={entry.trackId} track={tracks[entry.trackId]} accentColor={color} selected={selected === entry.entryId} onSelect={() => select({ list: "set", entryId: entry.entryId })} relinkable onRemove={() => removeEntry("set", entry.entryId)} dragData={{ kind: "set", ids: [entry.trackId], entryId: entry.entryId, label: trackDisplayName(tracks[entry.trackId], entry.trackId) }} /></DropZone>
          </div>)}
        </DropZone>
      )}
    </section>
  );
}
