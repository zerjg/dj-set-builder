import { trackDisplayName } from "@/lib/trackDisplay";
import { lastStepId, undo } from "@/store/history";
import { usePlaylistStore } from "@/store/playlist";
import { useSelectionStore, type SelectionList } from "@/store/selection";
import { useSetStore } from "@/store/set";
import { pushToast, useToastsStore } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import type { EntryId, SectionId, TrackId } from "@/types";

interface Located {
  trackId: TrackId;
  index: number;
  section?: SectionId;
}

function locate(list: SelectionList, entryId: EntryId): Located | null {
  if (list === "playlist") {
    const entries = usePlaylistStore.getState().entries;
    const index = entries.findIndex((e) => e.entryId === entryId);
    const entry = entries[index];
    return entry ? { trackId: entry.trackId, index } : null;
  }
  for (const section of useSetStore.getState().sections) {
    const index = section.entries.findIndex((e) => e.entryId === entryId);
    const entry = section.entries[index];
    if (entry) return { trackId: entry.trackId, index, section: section.id };
  }
  return null;
}

/** Уведомление последнего удаления: новое удаление заменяет его (DEL-02). */
let undoToast: number | null = null;

/**
 * DEL-01, DEL-02: удалить запись плейлиста или сета и показать уведомление «Отменить» на 5 с.
 * «Отменить» откатывает шаг истории (DEL-03), если он последний; иначе возвращает трек на прежнее место.
 */
export function removeEntry(list: SelectionList, entryId: EntryId): void {
  const found = locate(list, entryId);
  if (!found) return;
  if (list === "playlist") usePlaylistStore.getState().remove(entryId);
  else useSetStore.getState().removeEntry(entryId);
  const selection = useSelectionStore.getState();
  if (selection.selected?.entryId === entryId) selection.clear();

  const step = lastStepId();
  const name = trackDisplayName(useTracksStore.getState().tracks[found.trackId], found.trackId);
  if (undoToast !== null) useToastsStore.getState().dismiss(undoToast);
  undoToast = pushToast({
    message: `Удалено: «${name}»`,
    action: {
      label: "Отменить",
      onClick: () => {
        if (step !== null && lastStepId() === step) {
          undo();
          return;
        }
        // Удаление уже отменено (Cmd/Ctrl+Z): запись вернулась с тем же id.
        if (locate(list, entryId)) return;
        if (found.section === undefined) usePlaylistStore.getState().add([found.trackId], found.index);
        else useSetStore.getState().insertTracks(found.section, [found.trackId], found.index);
      },
    },
  });
}

/** KEY-02: удалить выделенную запись. `false` — выделения нет или запись уже удалена. */
export function removeSelected(): boolean {
  const { selected, clear } = useSelectionStore.getState();
  if (selected === null) return false;
  if (!locate(selected.list, selected.entryId)) {
    clear();
    return false;
  }
  removeEntry(selected.list, selected.entryId);
  return true;
}
