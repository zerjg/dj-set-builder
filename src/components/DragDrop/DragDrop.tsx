import { DndContext, DragOverlay, PointerSensor, pointerWithin, useDraggable, useDroppable, useSensor, useSensors, type CollisionDetection, type DragEndEvent, type DragStartEvent } from "@dnd-kit/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState, type ReactNode } from "react";
import { commands } from "@/ipc";
import { isEditableTarget } from "@/lib/keyboard";
import { trackDisplayName } from "@/lib/trackDisplay";
import { usePlayerStore } from "@/store/player";
import { usePlaylistStore } from "@/store/playlist";
import { useSetStore } from "@/store/set";
import { pushToast } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import type { SectionId, TrackId } from "@/types";

const smallestTarget: CollisionDetection = (args) => pointerWithin(args).sort((a, b) => {
  const ra = args.droppableRects.get(a.id); const rb = args.droppableRects.get(b.id);
  return (ra ? ra.width * ra.height : Infinity) - (rb ? rb.width * rb.height : Infinity);
});

export type DragData = { kind: "library" | "playlist" | "set"; ids: TrackId[]; entryId?: string; label: string };
export type DropData = { kind: "playlist" | "section"; section?: SectionId; index?: number };

export function DragHandle({ data, children }: { data: DragData; children: ReactNode }) {
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id: `${data.kind}:${data.entryId ?? data.ids.join("|")}`, data });
  return <span ref={setNodeRef} {...attributes} {...listeners} className={`flex min-w-0 flex-1 cursor-grab items-center gap-2 ${isDragging ? "opacity-40" : ""}`}>{children}</span>;
}
export function DropZone({ id, data, children, className = "" }: { id: string; data: DropData; children?: ReactNode; className?: string }) {
  const { setNodeRef, isOver } = useDroppable({ id, data });
  return <div ref={setNodeRef} data-drop-kind={data.kind} data-drop-section={data.section} data-drop-index={data.index} className={`${className} ${isOver ? (data.index === undefined ? "ring-1 ring-inset ring-accent" : "border-t-accent") : ""}`}>{children}</div>;
}
function performDrop(source: DragData, target: DropData) {
  useTracksStore.getState().flushTracks();
  if (target.kind === "playlist") {
    if (source.kind === "library") usePlaylistStore.getState().add(source.ids, target.index);
    else if (source.kind === "playlist" && source.entryId) usePlaylistStore.getState().move(source.entryId, target.index ?? usePlaylistStore.getState().entries.length);
  } else if (target.section) {
    if (source.kind === "set" && source.entryId) useSetStore.getState().moveEntry(source.entryId, target.section, target.index);
    else useSetStore.getState().insertTracks(target.section, source.ids, target.index);
  }
}
function targetAt(x: number, y: number): DropData | null {
  const node = document.elementFromPoint(x / (window.devicePixelRatio || 1), y / (window.devicePixelRatio || 1))?.closest<HTMLElement>("[data-drop-kind]");
  if (!node) return null;
  const kind = node.dataset.dropKind;
  if (kind !== "playlist" && kind !== "section") return null;
  return { kind, section: node.dataset.dropSection as SectionId | undefined, index: node.dataset.dropIndex === undefined ? undefined : Number(node.dataset.dropIndex) };
}
export function DragDrop({ children }: { children: ReactNode }) {
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));
  const [active, setActive] = useState<DragData | null>(null);
  const [osOver, setOsOver] = useState(false);
  useEffect(() => {
    let disposed = false; let unlisten: (() => void) | undefined;
    try {
      getCurrentWindow().onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "leave") { setOsOver(false); return; }
        if (payload.type === "enter" || payload.type === "over") { setOsOver(targetAt(payload.position.x, payload.position.y) !== null); return; }
        setOsOver(false);
        const target = targetAt(payload.position.x, payload.position.y);
        if (!target) return;
        void commands.expandPaths(payload.paths).then(({ tracks, skipped }) => {
          useTracksStore.getState().upsertTracks(tracks); useTracksStore.getState().flushTracks();
          performDrop({ kind: "library", ids: tracks.map((t) => t.id), label: "" }, target);
          if (skipped) pushToast({ message: `Пропущено файлов: ${skipped}` });
        }).catch((e: unknown) => { console.error(e); pushToast({ kind: "error", message: "Не удалось добавить файлы" }); });
      }).then((fn) => { if (disposed) fn(); else unlisten = fn; }).catch((e: unknown) => console.error("Не удалось подписаться на перенос файлов", e));
    } catch { /* В тестах и браузере Tauri недоступен. */ }
    return () => { disposed = true; unlisten?.(); };
  }, []);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code !== "Space" || event.defaultPrevented || isEditableTarget(event.target)) return;
      if (event.target instanceof HTMLElement && event.target.closest("button, input, select, [role=button]")) return;
      const id = usePlayerStore.getState().trackId;
      if (id) { event.preventDefault(); void usePlayerStore.getState().togglePlay(id); }
    };
    window.addEventListener("keydown", onKey); return () => window.removeEventListener("keydown", onKey);
  }, []);
  const start = (event: DragStartEvent) => setActive(event.active.data.current as DragData);
  const end = (event: DragEndEvent) => { setActive(null); if (event.over) performDrop(event.active.data.current as DragData, event.over.data.current as DropData); };
  return <DndContext sensors={sensors} collisionDetection={smallestTarget} onDragStart={start} onDragEnd={end} onDragCancel={() => setActive(null)}><div className={`contents ${osOver ? "[&_[data-drop-kind]]:ring-1 [&_[data-drop-kind]]:ring-accent" : ""}`}>{children}</div><DragOverlay>{active && <div className="rounded border border-accent bg-panel px-3 py-2 text-sm shadow-lg">{active.label || trackDisplayName(useTracksStore.getState().tracks[active.ids[0] ?? ""], active.ids[0] ?? "")}</div>}</DragOverlay></DndContext>;
}
