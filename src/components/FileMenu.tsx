import { useEffect, useRef, useState } from "react";
import { ChevronDownIcon } from "@/components/icons";
import { importSession, revealSessionFile, saveSessionCopy } from "@/lib/session";

const ITEMS = [
  { label: "Сохранить копию сессии…", run: saveSessionCopy },
  { label: "Загрузить сессию из файла…", run: importSession },
  { label: "Показать файл сессии", run: revealSessionFile },
] as const;

/** SES-07: меню «Файл» в верхней панели (на macOS те же пункты есть и в строке меню). */
export function FileMenu() {
  const [open, setOpen] = useState(false);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    menuRef.current?.querySelector<HTMLElement>("[role=menuitem]")?.focus();
    const onPointer = (e: PointerEvent) => {
      if (e.target instanceof Node && !menuRef.current?.contains(e.target) && !buttonRef.current?.contains(e.target)) setOpen(false);
    };
    document.addEventListener("pointerdown", onPointer);
    return () => document.removeEventListener("pointerdown", onPointer);
  }, [open]);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) buttonRef.current?.focus();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    const items = [...(menuRef.current?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? [])];
    const index = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      items[(index + step + items.length) % items.length]?.focus();
    } else if (e.key === "Tab") {
      close(false);
    }
  };

  return (
    <div className="relative shrink-0">
      <button
        ref={buttonRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="flex cursor-pointer items-center gap-1 rounded border border-border bg-panel-2 px-2 py-1 text-sm text-text hover:border-accent"
      >
        Файл
        <ChevronDownIcon className="h-3.5 w-3.5" />
      </button>
      {open && (
        // eslint-disable-next-line jsx-a11y/interactive-supports-focus
        <div
          ref={menuRef}
          role="menu"
          aria-label="Файл"
          onKeyDown={onKeyDown}
          className="absolute left-0 top-full z-30 mt-1 flex w-64 flex-col rounded border border-border bg-panel-2 py-1 shadow-lg"
        >
          {ITEMS.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                close(true);
                void item.run();
              }}
              className="cursor-pointer px-3 py-1.5 text-left text-sm text-text hover:bg-panel focus:bg-panel focus:outline-none"
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
