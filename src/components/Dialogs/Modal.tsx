import { useEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";

const FOCUSABLE = 'button, input, select, textarea, [tabindex]:not([tabindex="-1"])';

const isDisabled = (el: HTMLElement) => "disabled" in el && el.disabled === true;

/** Остановки Tab: из группы радиокнопок — только отмеченная (или первая, если отмеченной нет). */
function tabStops(root: HTMLElement): HTMLElement[] {
  const all = [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => !isDisabled(el));
  return all.filter((el) => {
    if (!(el instanceof HTMLInputElement) || el.type !== "radio" || !el.name) return true;
    const group = all.filter((o): o is HTMLInputElement => o instanceof HTMLInputElement && o.type === "radio" && o.name === el.name);
    return el === (group.find((o) => o.checked) ?? group[0]);
  });
}

/** Открытые модальные окна по порядку: фокус удерживает только верхнее. */
const stack: HTMLElement[] = [];

interface ModalProps {
  labelledBy: string;
  /** Esc и запрос закрытия; окно может проигнорировать (например, во время записи). */
  onClose: () => void;
  children: ReactNode;
  className?: string;
}

/**
 * Модальное окно: фокус внутри (Tab по кругу, фокус, ушедший наружу, возвращается), Esc закрывает,
 * при закрытии фокус возвращается туда, где был. Первым получает фокус элемент с `data-autofocus`.
 */
export function Modal({ labelledBy, onClose, children, className = "w-[28rem]" }: ModalProps) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    stack.push(dialog);
    const first = dialog.querySelector<HTMLElement>("[data-autofocus]") ?? tabStops(dialog)[0];
    first?.focus();
    const onFocusIn = (e: FocusEvent) => {
      if (stack.at(-1) !== dialog || !(e.target instanceof Node) || dialog.contains(e.target)) return;
      (dialog.querySelector<HTMLElement>("[data-autofocus]") ?? tabStops(dialog)[0])?.focus();
    };
    document.addEventListener("focusin", onFocusIn);
    return () => {
      document.removeEventListener("focusin", onFocusIn);
      stack.splice(stack.indexOf(dialog), 1);
      if (previous?.isConnected) previous.focus();
    };
  }, []);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key !== "Tab" || !ref.current) return;
    const items = tabStops(ref.current);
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

