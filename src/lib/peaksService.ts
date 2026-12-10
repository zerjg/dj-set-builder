// Клиент пиков (D-04, §9.2): LRU в памяти, пакетные запросы видимых дорожек, подписки компонентов.
import { useSyncExternalStore } from "react";
import { commands, events } from "@/ipc";
import type { Peaks, PeaksErrorReason } from "@/ipc";
import { subscribeAll, type Subscriptions } from "@/lib/subscriptions";
import { useTracksStore } from "@/store/tracks";

/** Размер LRU пиков в памяти UI (§9.2). */
export const PEAKS_LRU_SIZE = 2000;
/** Запасной таймер для пакета видимых запросов, если `requestAnimationFrame` не сработает (вкладка скрыта). */
const FRAME_FALLBACK_MS = 50;

const cache = new Map<string, Peaks>(); // порядок вставки = порядок давности использования
const failed = new Map<string, PeaksErrorReason>();
const inflight = new Set<string>();
const listeners = new Map<string, Set<() => void>>();
let pendingVisible = new Set<string>();
let frameHandle: number | null = null;
let frameTimer: ReturnType<typeof setTimeout> | null = null;

const notify = (id: string) => {
  for (const cb of [...(listeners.get(id) ?? [])]) cb();
};

const touch = (id: string, value: Peaks) => {
  cache.delete(id);
  cache.set(id, value);
};

const logFailure = (what: string, e: unknown) => console.error(`peaks: ${what}`, e);

/** Пики из памяти без изменения LRU (для снимка `useSyncExternalStore`). */
export function peekPeaks(id: string): Peaks | undefined {
  return cache.get(id);
}

/** Причина, по которой пики не посчитаны (`peaks:error`), либо `undefined`. */
export function peaksFailure(id: string): PeaksErrorReason | undefined {
  return failed.get(id);
}

/** Подписка на изменение пиков/ошибки трека. Возвращает отписку. */
export function subscribePeaks(id: string, cb: () => void): () => void {
  let set = listeners.get(id);
  if (!set) {
    set = new Set();
    listeners.set(id, set);
  }
  set.add(cb);
  return () => {
    set.delete(cb);
    if (set.size === 0 && listeners.get(id) === set) listeners.delete(id);
  };
}

/** Хук: пики трека (или `undefined`, пока их нет). Ссылка стабильна, пока пики не заменены. */
export function usePeaks(id: string): Peaks | undefined {
  return useSyncExternalStore(
    (cb) => subscribePeaks(id, cb),
    () => peekPeaks(id),
  );
}

const isKnown = (id: string) => {
  const hit = cache.get(id);
  if (hit) {
    touch(id, hit);
    return true;
  }
  return failed.has(id);
};

function flushVisible() {
  if (frameHandle !== null) cancelAnimationFrame(frameHandle);
  if (frameTimer !== null) clearTimeout(frameTimer);
  frameHandle = null;
  frameTimer = null;
  const ids = [...pendingVisible].filter((id) => !isKnown(id) && !inflight.has(id));
  pendingVisible = new Set();
  if (ids.length === 0) return;
  for (const id of ids) inflight.add(id);
  const release = () => {
    for (const id of ids) inflight.delete(id);
  };
  try {
    commands.requestPeaks(ids, "visible").catch((e: unknown) => {
      release();
      logFailure("request_peaks(visible)", e);
    });
  } catch (e) {
    release();
    logFailure("request_peaks(visible)", e);
  }
}

/** Дорожка стала видимой: запросить пики, если их ещё нет. Запросы за кадр уходят одним вызовом. */
export function requestVisible(id: string): void {
  if (isKnown(id) || inflight.has(id)) return;
  pendingVisible.add(id);
  if (frameHandle !== null || frameTimer !== null) return;
  if (typeof requestAnimationFrame === "function") frameHandle = requestAnimationFrame(flushVisible);
  frameTimer = setTimeout(flushVisible, FRAME_FALLBACK_MS);
}

/** LIB-04: фоновый расчёт пиков (заменяет фоновую очередь Rust целиком); известные UI id не отправляются. */
export function requestBackground(ids: readonly string[]): void {
  const todo = ids.filter((id) => !cache.has(id) && !failed.has(id));
  if (todo.length === 0) return;
  try {
    commands.requestPeaks(todo, "background").catch((e: unknown) => logFailure("request_peaks(background)", e));
  } catch (e) {
    logFailure("request_peaks(background)", e);
  }
}

/** Сбросить запомненную ошибку и запросить пики заново. */
export function retry(id: string): void {
  if (!failed.delete(id)) return;
  notify(id);
  requestVisible(id);
}

function onReady(p: Peaks) {
  inflight.delete(p.id);
  failed.delete(p.id);
  touch(p.id, p);
  while (cache.size > PEAKS_LRU_SIZE) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
  if (p.duration !== null) useTracksStore.getState().setDurations({ [p.id]: p.duration });
  notify(p.id);
}

function onError(id: string, reason: PeaksErrorReason) {
  inflight.delete(id);
  failed.set(id, reason);
  notify(id);
}

let active: Subscriptions | null = null;

/** Глобальная подписка на `peaks:ready` / `peaks:error`. Повторный вызов возвращает ту же подписку. */
export function init(): Subscriptions {
  if (active) return active;
  const subs = subscribeAll([
    () => events.peaksReady.listen((e) => onReady(e.payload)),
    () => events.peaksError.listen((e) => onError(e.payload.id, e.payload.reason)),
  ]);
  const handle: Subscriptions = {
    ready: subs.ready.catch((e: unknown) => {
      if (active === handle) active = null;
      throw e;
    }),
    dispose: () => {
      if (active === handle) active = null;
      subs.dispose();
    },
  };
  active = handle;
  return handle;
}

/** Только для тестов: сбрасывает всё состояние модуля. */
export function resetForTests(): void {
  active?.dispose();
  active = null;
  cache.clear();
  failed.clear();
  inflight.clear();
  listeners.clear();
  pendingVisible = new Set();
  if (frameHandle !== null) cancelAnimationFrame(frameHandle);
  if (frameTimer !== null) clearTimeout(frameTimer);
  frameHandle = null;
  frameTimer = null;
}
