import { useEffect, useRef, type ReactNode } from "react";
import { ChevronLeftIcon, ChevronRightIcon } from "./icons";

interface Props {
  title: string;
  side: "left" | "right";
  collapsed: boolean;
  onToggle: () => void;
  children: ReactNode;
  headerActions?: ReactNode;
}

export function CollapsiblePanel({ title, side, collapsed, onToggle, children, headerActions }: Props) {
  const borderSide = side === "left" ? "border-r" : "border-l";
  const stripRef = useRef<HTMLButtonElement>(null);
  const toggleRef = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);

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
      aria-label={title}
      className={`flex h-full shrink-0 flex-col bg-panel ${borderSide} border-border ${collapsed ? "w-9" : "w-80"}`}
    >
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
