import {
  DndContext,
  DragOverlay,
  PointerSensor,
  pointerWithin,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
  type CollisionDetection,
  type DragEndEvent,
  type DragStartEvent,
} from "@dnd-kit/core";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState, type ReactNode } from "react";
import { commands } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { isEditableTarget } from "@/lib/keyboard";
import { usePlayerStore } from "@/store/player";
import { pushToast } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import type { SectionId } from "@/types";
import { createDropQueue, osDropPoint } from "./osDrop";
import { performDrop, type DragData, type DropData } from "./performDrop";

const smallestTarget: CollisionDetection = (args) => {
  const area = (id: string | number) => {
    const rect = args.droppableRects.get(id);
    return rect ? rect.width * rect.height : Infinity;
  };
  return pointerWithin(args).sort((a, b) => area(a.id) - area(b.id));
};

export type { DragData, DropData } from "./performDrop";

export function DragHandle({ data, children }: { data: DragData; children: ReactNode }) {
  const id = data.folderPath === undefined ? `${data.kind}:${data.entryId ?? data.ids[0]}` : `folder:${data.folderPath}`;
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id, data });
  return (
    <span ref={setNodeRef} {...attributes} {...listeners} className={`flex min-w-0 flex-1 cursor-grab items-center gap-2 ${isDragging ? "opacity-40" : ""}`}>
      {children}
    </span>
  );
}

export function DropZone({ id, data, children, className = "" }: { id: string; data: DropData; children?: ReactNode; className?: string }) {
  const { setNodeRef, isOver } = useDroppable({ id, data });
  const indicator = data.index === undefined ? "ring-1 ring-inset ring-accent" : "border-t-accent";
  return (
    <div ref={setNodeRef} data-drop-kind={data.kind} data-drop-section={data.section} data-drop-index={data.index} className={`${className} ${isOver ? indicator : ""}`}>
      {children}
    </div>
  );
}

function targetAt(x: number, y: number): DropData | null {
  const point = osDropPoint(x, y, window.devicePixelRatio || 1, navigator.platform, navigator.userAgent);
  const node = document.elementFromPoint(point.x, point.y)?.closest<HTMLElement>("[data-drop-kind]");
  if (!node) return null;
  const { dropKind, dropSection, dropIndex } = node.dataset;
  if (dropKind !== "playlist" && dropKind !== "section") return null;
  return { kind: dropKind, section: dropSection as SectionId | undefined, index: dropIndex === undefined ? undefined : Number(dropIndex) };
}

export function DragDrop({ children }: { children: ReactNode }) {
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));
  const [active, setActive] = useState<DragData | null>(null);
  const [osOver, setOsOver] = useState(false);
  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const enqueue = createDropQueue();

    getCurrentWindow().onDragDropEvent(({ payload }) => {
      if (payload.type === "leave") {
        setOsOver(false);
        return;
      }
      const target = targetAt(payload.position.x, payload.position.y);
      if (payload.type !== "drop") {
        setOsOver(target !== null);
        return;
      }
      setOsOver(false);
      if (!target) return;

      enqueue(async () => {
        if (disposed) return;
        try {
          const { tracks, skipped } = await commands.expandPaths(payload.paths);
          if (disposed) return;
          useTracksStore.getState().upsertTracks(tracks);
          performDrop({ kind: "library", ids: tracks.map((track) => track.id), label: "" }, target);
          if (skipped > 0) pushToast({ message: `Пропущено файлов: ${skipped}` });
        } catch (error) {
          if (!disposed) pushToast({ kind: "error", message: errorMessage(error, "Не удалось добавить файлы") });
        }
      });
    }).then((cleanup) => {
      const stop = () => Promise.resolve(cleanup()).catch((error: unknown) => console.error(error));
      if (disposed) void stop();
      else unlisten = () => { void stop(); };
    }).catch((error: unknown) => console.error("Не удалось подписаться на перенос файлов", error));

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code !== "Space" || event.defaultPrevented || isEditableTarget(event.target)) return;
      if (event.target instanceof HTMLElement && event.target.closest("button, input, select, [role=button]")) return;
      const player = usePlayerStore.getState();
      if (player.trackId === null) return;
      event.preventDefault();
      void player.togglePlay(player.trackId);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const start = (event: DragStartEvent) => setActive(event.active.data.current as DragData);
  const end = (event: DragEndEvent) => {
    setActive(null);
    if (event.over) performDrop(event.active.data.current as DragData, event.over.data.current as DropData);
  };
  return (
    <DndContext sensors={sensors} collisionDetection={smallestTarget} onDragStart={start} onDragEnd={end} onDragCancel={() => setActive(null)}>
      <div className={`contents ${osOver ? "[&_[data-drop-kind]]:ring-1 [&_[data-drop-kind]]:ring-accent" : ""}`}>
        {children}
      </div>
      <DragOverlay>
        {active && <div className="rounded border border-accent bg-panel px-3 py-2 text-sm shadow-lg">{active.label}</div>}
      </DragOverlay>
    </DndContext>
  );
}
