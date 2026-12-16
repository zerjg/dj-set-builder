import { CollapsiblePanel } from "@/components/CollapsiblePanel";
import { DropZone } from "@/components/DragDrop/DragDrop";
import { TrackRow } from "@/components/TrackRow";
import { WaveformWidthProvider } from "@/components/WaveformWidthProvider";
import { removeEntry } from "@/lib/entryActions";
import { trackDisplayName } from "@/lib/trackDisplay";
import { usePlaylistStore } from "@/store/playlist";
import { useSelectionStore } from "@/store/selection";
import { useTracksStore } from "@/store/tracks";
import { useUiStore } from "@/store/ui";

export function PlaylistPanel() {
  const collapsed = useUiStore((s) => s.playlistPanelCollapsed);
  const toggle = useUiStore((s) => s.togglePlaylistPanel);
  const width = useUiStore((s) => s.playlistPanelWidth);
  const resize = useUiStore((s) => s.setPlaylistPanelWidth);
  const entries = usePlaylistStore((s) => s.entries);
  const highlighted = usePlaylistStore((s) => s.highlighted);
  const selected = useSelectionStore((s) => (s.selected?.list === "playlist" ? s.selected.entryId : null));
  const select = useSelectionStore((s) => s.select);
  const tracks = useTracksStore((s) => s.tracks);
  return <CollapsiblePanel title="Кастомный плейлист" side="right" collapsed={collapsed} onToggle={toggle} resize={{ width, onResize: resize }}>
    <DropZone id="playlist" data={{ kind: "playlist" }} className="min-h-full">
      <WaveformWidthProvider>
        {entries.length === 0 && <p className="p-4 text-xs text-muted">Перетащите сюда треки из библиотеки или файлы из Finder/Explorer</p>}
        {entries.map((entry, index) => <div key={entry.entryId} className={highlighted === entry.trackId ? "bg-accent/30" : ""}>
          <DropZone id={`playlist-insert:${entry.entryId}`} data={{ kind: "playlist", index }} className="border-t-2 border-transparent">
          <TrackRow id={entry.trackId} track={tracks[entry.trackId]} selected={selected === entry.entryId} onSelect={() => select({ list: "playlist", entryId: entry.entryId })} relinkable onRemove={() => removeEntry("playlist", entry.entryId)} dragData={{ kind: "playlist", ids: [entry.trackId], entryId: entry.entryId, label: trackDisplayName(tracks[entry.trackId], entry.trackId) }} /></DropZone>
        </div>)}
        {entries.length > 0 && <DropZone id="playlist-end" data={{ kind: "playlist" }} className="h-6 border-t-2 border-transparent" />}
      </WaveformWidthProvider>
    </DropZone>
  </CollapsiblePanel>;
}
