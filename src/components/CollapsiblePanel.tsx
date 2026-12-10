import { useEffect, useId, useRef, type ReactNode } from "react";
import { ChevronLeftIcon, ChevronRightIcon } from "./icons";
import { MAX_PANEL_WIDTH, MIN_PANEL_WIDTH } from "@/store/ui";

interface Props {
  title: string;
  side: "left" | "right";
  collapsed: boolean;
  onToggle: () => void;
  children: ReactNode;
  headerActions?: ReactNode;
  resize?: { width: number; onResize: (width: number) => void };
}

export function CollapsiblePanel({ title, side, collapsed, onToggle, children, headerActions, resize }: Props) {
  const borderSide = side === "left" ? "border-r" : "border-l";
  const panelId = useId();
  const stripRef = useRef<HTMLButtonElement>(null);
  const toggleRef = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  const drag = useRef<AbortController | null>(null);

  useEffect(() => () => drag.current?.abort(), []);

  // Кнопка-переключатель при смене состояния заменяется другой — переносим на неё фокус,
  // но только если переключение инициировано кнопкой (а не внешним состоянием).
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    (collapsed ? stripRef.current : toggleRef.current)?.focus();
  }, [collapsed]);

  const handleToggle = () => {
    refocus.current = true;
    onToggle();
  };

  // Развёрнутая «лицевая» кнопка: шеврон указывает, куда панель уедет.
  const CollapseIcon = side === "left" ? ChevronLeftIcon : ChevronRightIcon;
  const ExpandIcon = side === "left" ? ChevronRightIcon : ChevronLeftIcon;

  const toggleButton = (
    <button
      ref={toggleRef}
      type="button"
      onClick={handleToggle}
      aria-label={`Свернуть панель «${title}»`}
      aria-expanded={true}
      title="Свернуть"
      className="flex h-6 w-6 cursor-pointer items-center justify-center rounded text-muted hover:bg-panel-2 hover:text-text"
    >
      <CollapseIcon />
    </button>
  );

  return (
    <aside
      id={panelId}
      aria-label={title}
      className={`relative flex h-full flex-col bg-panel ${borderSide} border-border ${
        collapsed ? "w-9 shrink-0" : resize ? "min-w-[220px] shrink" : "w-80 shrink-0"
      }`}
      style={!collapsed && resize ? { flexBasis: resize.width } : undefined}
    >
      {/* eslint-disable jsx-a11y/no-noninteractive-element-interactions, jsx-a11y/no-noninteractive-tabindex -- Фокусируемый разделитель меняет ширину по шаблону ARIA Window Splitter. */}
      {!collapsed && resize && (
        <div
          role="separator"
          tabIndex={0}
          aria-label={`Ширина панели «${title}»`}
          aria-controls={panelId}
          aria-orientation="vertical"
          aria-valuemin={MIN_PANEL_WIDTH}
          aria-valuemax={MAX_PANEL_WIDTH}
          aria-valuenow={resize.width}
          className="absolute inset-y-0 -left-1 z-10 w-2 cursor-col-resize touch-none hover:bg-accent/40 focus-visible:bg-accent/60"
          onPointerDown={(event) => {
            if (event.button !== 0 || !event.isPrimary) return;
            event.preventDefault();
            const width = event.currentTarget.parentElement?.getBoundingClientRect().width || resize.width;
            const { pointerId, clientX } = event;
            drag.current?.abort();
            const controller = new AbortController();
            drag.current = controller;
            const { signal } = controller;
            const stop = () => controller.abort();
            const stopPointer = (end: PointerEvent) => { if (end.pointerId === pointerId) stop(); };
            window.addEventListener("pointermove", (move) => {
              if (move.pointerId === pointerId) resize.onResize(width + clientX - move.clientX);
            }, { signal });
            window.addEventListener("pointerup", stopPointer, { signal });
            window.addEventListener("pointercancel", stopPointer, { signal });
            window.addEventListener("blur", stop, { signal, once: true });
          }}
          onKeyDown={(event) => {
            const width = event.currentTarget.parentElement?.getBoundingClientRect().width || resize.width;
            switch (event.key) {
              case "ArrowLeft": resize.onResize(width + 16); break;
              case "ArrowRight": resize.onResize(width - 16); break;
              case "Home": resize.onResize(MIN_PANEL_WIDTH); break;
              case "End": resize.onResize(MAX_PANEL_WIDTH); break;
              default: return;
            }
            event.preventDefault();
          }}
        />
      )}
      {/* eslint-enable jsx-a11y/no-noninteractive-element-interactions, jsx-a11y/no-noninteractive-tabindex */}
      {collapsed ? (
        <button
          ref={stripRef}
          type="button"
          onClick={handleToggle}
          aria-label={`Развернуть панель «${title}»`}
          aria-expanded={false}
          title={`Развернуть: ${title}`}
          className="flex h-full w-full cursor-pointer flex-col items-center gap-2 py-3 text-sm text-muted hover:bg-panel-2 hover:text-text"
        >
          <ExpandIcon />
          <span className="[writing-mode:vertical-rl]">{title}</span>
        </button>
      ) : (
        <header className="flex h-10 shrink-0 items-center gap-2 border-b border-border px-3">
          {side === "right" && toggleButton}
          <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{title}</h2>
          {headerActions}
          {side === "left" && toggleButton}
        </header>
      )}
      {/* Содержимое не размонтируется: сохраняется обычное состояние React. `hidden` = display:none —
          не видно, не фокусируется, скрыто от скринридеров. Виртуализированные списки внутри
          display:none теряют размеры и позицию прокрутки, поэтому они сами не рендерятся при
          `collapsed` и восстанавливают состояние при открытии (см. LibraryPanel). */}
      <div hidden={collapsed} className="min-h-0 flex-1 overflow-y-auto">
        {children}
      </div>
    </aside>
  );
}
