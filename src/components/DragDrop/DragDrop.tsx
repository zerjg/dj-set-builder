import {
  DndContext,
  DragOverlay,
  PointerSensor,
  pointerWithin,
  useDndContext,
  useDndMonitor,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
  type CollisionDetection,
  type DragEndEvent,
  type DragOverEvent,
  type DragStartEvent,
} from "@dnd-kit/core";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { MiniWaveform } from "@/components/MiniWaveform";
import { commands } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { useSetStore } from "@/store/set";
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

/** DND-04: через сколько мс удержания над заголовком свёрнутой секции она раскрывается. */
export const AUTO_EXPAND_MS = 600;
const SECTION_HEADER_PREFIX = "section-header:";

/**
 * DND-04: раскрывает свёрнутую секцию, если перетаскиваемый трек 600 мс держат над её заголовком.
 * После раскрытия координаты зон приёма пересчитываются: секции ниже сдвинулись.
 */
function AutoExpandSections() {
  const dnd = useDndContext();
  const timer = useRef<{ over: string; handle: ReturnType<typeof setTimeout> } | null>(null);
  const dndRef = useRef(dnd);
  useEffect(() => {
    dndRef.current = dnd;
  });
  const stop = () => {
    if (timer.current) clearTimeout(timer.current.handle);
    timer.current = null;
  };
  useEffect(() => stop, []);
  useDndMonitor({
    onDragOver: ({ over }: DragOverEvent) => {
      const overId = over === null ? null : String(over.id);
      if (timer.current?.over === overId) return;
      stop();
      if (overId === null || !overId.startsWith(SECTION_HEADER_PREFIX)) return;
      const section = (over?.data.current as DropData | undefined)?.section;
      const collapsed = useSetStore.getState().sections.find((s) => s.id === section)?.collapsed;
      if (section === undefined || !collapsed) return;
      timer.current = {
        over: overId,
        handle: setTimeout(() => {
          timer.current = null;
          useSetStore.getState().setSectionCollapsed(section, false);
          requestAnimationFrame(() => {
            const ctx = dndRef.current;
            ctx.measureDroppableContainers(ctx.droppableContainers.getEnabled().map((c) => c.id));
          });
        }, AUTO_EXPAND_MS),
      };
    },
    onDragEnd: stop,
    onDragCancel: stop,
  });
  return null;
}

function DragPreview({ data }: { data: DragData }) {
  const id = data.folderPath === undefined ? data.ids[0] : undefined;
  return (
    <div className="flex flex-col gap-1 rounded border border-accent bg-panel px-3 py-2 text-sm shadow-lg">
      <span className="max-w-[200px] truncate">{data.label}</span>
      {id !== undefined && <MiniWaveform id={id} />}
    </div>
  );
}

/** `onSelect` — клик или Enter по ручке и названию выделяют строку (TRK-09); `selected` — строка выделена. */
export function DragHandle({ data, children, onSelect, selected }: { data: DragData; children: ReactNode; onSelect?: () => void; selected?: boolean }) {
  const id = data.folderPath === undefined ? `${data.kind}:${data.entryId ?? data.ids[0]}` : `folder:${data.folderPath}`;
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id, data });
  return (
    <span
      ref={setNodeRef}
      {...attributes}
      role="button"
      tabIndex={attributes.tabIndex}
      aria-pressed={onSelect ? selected === true : attributes["aria-pressed"]}
      {...listeners}
      onClick={onSelect}
      onKeyDown={onSelect && ((e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          onSelect();
        }
      })}
      className={`flex min-w-0 flex-1 cursor-grab items-center gap-2 ${isDragging ? "opacity-40" : ""}`}
    >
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

  const start = (event: DragStartEvent) => setActive(event.active.data.current as DragData);
  const end = (event: DragEndEvent) => {
    setActive(null);
    if (event.over) performDrop(event.active.data.current as DragData, event.over.data.current as DropData);
  };
  return (
    <DndContext sensors={sensors} collisionDetection={smallestTarget} onDragStart={start} onDragEnd={end} onDragCancel={() => setActive(null)}>
      <AutoExpandSections />
      <div className={`contents ${osOver ? "[&_[data-drop-kind]]:ring-1 [&_[data-drop-kind]]:ring-accent" : ""}`}>
        {children}
      </div>
      <DragOverlay>
        {active && <DragPreview data={active} />}
      </DragOverlay>
    </DndContext>
  );
}
