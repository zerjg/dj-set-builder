import { collectFileIdsInOrder, findFolder } from "@/lib/tree";
import { useLibraryStore } from "@/store/library";
import { usePlaylistStore } from "@/store/playlist";
import { useSetStore } from "@/store/set";
import { useTracksStore } from "@/store/tracks";
import type { SectionId, TrackId } from "@/types";

export type DragData = {
  kind: "library" | "playlist" | "set";
  ids: TrackId[];
  entryId?: string;
  folderPath?: string;
  label: string;
};
export type DropData = { kind: "playlist" | "section"; section?: SectionId; index?: number };

export function performDrop(source: DragData, target: DropData) {
  const { tree } = useLibraryStore.getState();
  const folder = source.folderPath === undefined || tree === null ? undefined : findFolder(tree, source.folderPath);
  const ids = folder === undefined ? source.ids : collectFileIdsInOrder(folder);
  useTracksStore.getState().flushTracks();
  if (target.kind === "playlist") {
    const playlist = usePlaylistStore.getState();
    if (source.kind === "library") playlist.add(ids, target.index);
    if (source.kind === "playlist" && source.entryId) {
      playlist.move(source.entryId, target.index ?? playlist.entries.length);
    }
    // PL-08: запись сета перемещается; если трек уже в плейлисте, строка подсвечивается.
    if (source.kind === "set" && source.entryId) {
      playlist.add(source.ids, target.index);
      useSetStore.getState().removeEntry(source.entryId);
    }
    return;
  }
  if (target.section === undefined) return;
  const set = useSetStore.getState();
  if (source.kind === "set" && source.entryId) {
    set.moveEntry(source.entryId, target.section, target.index);
  } else {
    set.insertTracks(target.section, ids, target.index);
  }
}
