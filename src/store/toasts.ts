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
/** В стеке не больше стольких тостов: самые старые вытесняются. */
export const MAX_TOASTS = 4;

export interface ToastsState {
  toasts: Toast[];
  /** Тост с тем же текстом и видом не дублируется: у существующего продлевается таймер. */
  push: (opts: ToastOptions) => number;
  dismiss: (id: number) => void;
  /** Остановить таймер (наведение, фокус). */
  pause: (id: number) => void;
  /** Запустить таймер заново на оставшееся время. */
  resume: (id: number) => void;
}

interface Timer {
  timeoutMs: number;
  remaining: number;
  startedAt: number;
  handle: ReturnType<typeof setTimeout> | null;
}

let nextId = 1;
const timers = new Map<number, Timer>();

export const useToastsStore = create<ToastsState>()((set, get) => {
  const start = (id: number, t: Timer, ms: number) => {
    if (t.handle !== null) clearTimeout(t.handle);
    t.remaining = ms;
    t.startedAt = Date.now();
    t.handle = ms > 0 ? setTimeout(() => get().dismiss(id), ms) : null;
  };

  return {
    toasts: [],
    push: ({ message, kind = "info", action, timeoutMs = DEFAULT_TOAST_TIMEOUT_MS }) => {
      const dup = get().toasts.find((t) => t.message === message && t.kind === kind);
      if (dup) {
        const t = timers.get(dup.id);
        // Если тост сейчас на паузе (под курсором), он остаётся на паузе с полным временем.
        if (t) {
          if (t.handle === null && t.remaining > 0) t.remaining = t.timeoutMs;
          else start(dup.id, t, t.timeoutMs);
        }
        return dup.id;
      }
      const id = nextId++;
      const t: Timer = { timeoutMs, remaining: timeoutMs, startedAt: Date.now(), handle: null };
      timers.set(id, t);
      start(id, t, timeoutMs);
      set((s) => ({ toasts: [...s.toasts, { id, message, kind, action }] }));
      // Лишние вытесняются начиная с самых старых; тосты без таймера (`timeoutMs: 0`) — в последнюю очередь.
      let excess = get().toasts.length - MAX_TOASTS;
      if (excess > 0) {
        const candidates = [...get().toasts.filter((x) => x.id !== id)];
        candidates.sort((a, b) => Number((timers.get(a.id)?.timeoutMs ?? 0) <= 0) - Number((timers.get(b.id)?.timeoutMs ?? 0) <= 0));
        for (const old of candidates) {
          if (excess-- <= 0) break;
          get().dismiss(old.id);
        }
      }
      return id;
    },
    dismiss: (id) => {
      const t = timers.get(id);
      if (t) {
        if (t.handle !== null) clearTimeout(t.handle);
        timers.delete(id);
      }
      set((s) => (s.toasts.some((x) => x.id === id) ? { toasts: s.toasts.filter((x) => x.id !== id) } : s));
    },
    pause: (id) => {
      const t = timers.get(id);
      if (!t || t.handle === null) return;
      clearTimeout(t.handle);
      t.handle = null;
      t.remaining = Math.max(0, t.remaining - (Date.now() - t.startedAt));
    },
    resume: (id) => {
      const t = timers.get(id);
      if (!t || t.handle !== null || t.timeoutMs <= 0) return;
      start(id, t, t.remaining > 0 ? t.remaining : t.timeoutMs);
    },
  };
});

/** Показывает тост; возвращает его id (для `useToastsStore.getState().dismiss`). */
export function pushToast(opts: ToastOptions): number {
  return useToastsStore.getState().push(opts);
}
