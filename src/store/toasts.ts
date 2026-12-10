import { create } from "zustand";

export type ToastKind = "info" | "error";

export interface ToastOptions {
  message: string;
  kind?: ToastKind;
  /** Кнопка в тосте (например «Отменить», DEL-02). После нажатия тост закрывается. */
  action?: { label: string; onClick: () => void };
  /** Через сколько мс тост исчезнет; `0` — не исчезает сам. По умолчанию 5000. */
  timeoutMs?: number;
}

export interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
  action?: { label: string; onClick: () => void };
}

export const DEFAULT_TOAST_TIMEOUT_MS = 5000;

export interface ToastsState {
  toasts: Toast[];
  push: (opts: ToastOptions) => number;
  dismiss: (id: number) => void;
}

let nextId = 1;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export const useToastsStore = create<ToastsState>()((set, get) => ({
  toasts: [],
  push: ({ message, kind = "info", action, timeoutMs = DEFAULT_TOAST_TIMEOUT_MS }) => {
    const id = nextId++;
    set((s) => ({ toasts: [...s.toasts, { id, message, kind, action }] }));
    if (timeoutMs > 0) timers.set(id, setTimeout(() => get().dismiss(id), timeoutMs));
    return id;
  },
  dismiss: (id) => {
    const timer = timers.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      timers.delete(id);
    }
    set((s) => (s.toasts.some((t) => t.id === id) ? { toasts: s.toasts.filter((t) => t.id !== id) } : s));
  },
}));

/** Показывает тост; возвращает его id (для `useToastsStore.getState().dismiss`). */
export function pushToast(opts: ToastOptions): number {
  return useToastsStore.getState().push(opts);
}
