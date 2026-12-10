import type { ReactNode } from "react";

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

  if (collapsed) {
    return (
      <aside className={`flex h-full w-9 shrink-0 flex-col bg-panel ${borderSide} border-border`}>
        <button
          type="button"
          onClick={onToggle}
          aria-label={`Развернуть панель «${title}»`}
          aria-expanded={false}
          title={`Развернуть: ${title}`}
          className="flex h-full w-full cursor-pointer flex-col items-center gap-2 py-3 text-sm text-muted hover:bg-panel-2 hover:text-text"
        >
          <span aria-hidden>{side === "left" ? "⟩" : "⟨"}</span>
          <span className="[writing-mode:vertical-rl]">{title}</span>
        </button>
      </aside>
    );
  }

  return (
    <aside className={`flex h-full w-80 shrink-0 flex-col bg-panel ${borderSide} border-border`}>
      <header className="flex h-10 shrink-0 items-center gap-2 border-b border-border px-3">
        {side === "right" && <ToggleButton title={title} side={side} onToggle={onToggle} />}
        <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{title}</h2>
        {headerActions}
        {side === "left" && <ToggleButton title={title} side={side} onToggle={onToggle} />}
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">{children}</div>
    </aside>
  );
}

function ToggleButton({ title, side, onToggle }: { title: string; side: "left" | "right"; onToggle: () => void }) {
  return (
    <button
      type="button"
      onClick={onToggle}
      aria-label={`Свернуть панель «${title}»`}
      aria-expanded={true}
      title="Свернуть"
      className="flex h-6 w-6 cursor-pointer items-center justify-center rounded text-muted hover:bg-panel-2 hover:text-text"
    >
      {side === "left" ? "⟨" : "⟩"}
    </button>
  );
}
