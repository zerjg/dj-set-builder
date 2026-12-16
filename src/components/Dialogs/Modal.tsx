import { useEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";

const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), select, [tabindex]:not([tabindex="-1"])';

interface ModalProps {
  labelledBy: string;
  onClose: () => void;
  children: ReactNode;
  className?: string;
}

/** Модальное окно: фокус внутри (Tab по кругу), Esc закрывает, фокус возвращается туда, где был. */
export function Modal({ labelledBy, onClose, children, className = "w-[28rem]" }: ModalProps) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const first = ref.current?.querySelector<HTMLElement>("[data-autofocus]") ?? ref.current?.querySelector<HTMLElement>(FOCUSABLE);
    first?.focus();
    return () => previous?.focus();
  }, []);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key !== "Tab") return;
    const items = [...(ref.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])];
    const first = items[0];
    const last = items[items.length - 1];
    if (!first || !last) return;
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };
  return createPortal(
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/50">
      {/* eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions */}
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        onKeyDown={onKeyDown}
        className={`${className} max-h-[90vh] max-w-[90vw] overflow-y-auto rounded border border-border bg-panel p-4 shadow-xl`}
      >
        {children}
      </div>
    </div>,
    document.body,
  );
}

export const BUTTON = "cursor-pointer rounded border border-border bg-panel-2 px-3 py-1 text-sm hover:border-accent disabled:cursor-default disabled:opacity-50";
export const PRIMARY_BUTTON = "cursor-pointer rounded border border-accent bg-accent px-3 py-1 text-sm text-white hover:brightness-110";
