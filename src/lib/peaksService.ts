// Клиент пиков (D-04, §9.2): LRU в памяти, пакетные запросы видимых дорожек, подписки компонентов.
import { useCallback, useSyncExternalStore } from "react";
import { commands, events } from "@/ipc";
import type { Peaks, PeaksErrorReason } from "@/ipc";
import { subscribeAll, type Subscriptions } from "@/lib/subscriptions";
import { useTracksStore } from "@/store/tracks";

/** Размер LRU пиков в памяти UI (§9.2). */
export const PEAKS_LRU_SIZE = 2000;
/** Запасной таймер для пакета видимых запросов, если `requestAnimationFrame` не сработает (вкладка скрыта). */
const FRAME_FALLBACK_MS = 50;
/** Минимальный интервал между фоновыми запросами (§8.2). */
export const BACKGROUND_INTERVAL_MS = 2000;
/** Повтор отклонённого запроса видимых пиков. */
export const RETRY_DELAY_MS = 2000;
export const MAX_ATTEMPTS = 3;

const cache = new Map<string, Peaks>(); // порядок вставки = порядок давности использования
const failed = new Map<string, PeaksErrorReason>();
const inflight = new Set<string>();
const listeners = new Map<string, Set<() => void>>();
let pendingVisible = new Set<string>();
let frameHandle: number | null = null;
let frameTimer: ReturnType<typeof setTimeout> | null = null;
/** Подписки на события установлены: до этого запросы видимых не отправляются (ответ был бы потерян). */
let eventsReady = false;
const attempts = new Map<string, number>();
// Фоновый запрос: набор id последнего отправленного, отложенный и время отправки.
let lastBackground: ReadonlySet<string> | null = null;
let sendingBackground: ReadonlySet<string> | null = null;
let pendingBackground: readonly string[] | null = null;
let backgroundTimer: ReturnType<typeof setTimeout> | null = null;
let lastBackgroundAt = Number.NEGATIVE_INFINITY;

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
  const subscribe = useCallback((cb: () => void) => subscribePeaks(id, cb), [id]);
  return useSyncExternalStore(subscribe, () => peekPeaks(id));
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
  if (active && !eventsReady) return; // дождёмся `ready` подписки: пакет уйдёт из init
  const ids = [...pendingVisible].filter((id) => !isKnown(id) && !inflight.has(id));
  pendingVisible = new Set();
  if (ids.length === 0) return;
  for (const id of ids) inflight.add(id);
  const fail = (e: unknown) => {
    logFailure("request_peaks(visible)", e);
    for (const id of ids) {
      inflight.delete(id);
      const n = (attempts.get(id) ?? 0) + 1;
      if (n >= MAX_ATTEMPTS) {
        attempts.delete(id);
        continue;
      }
      attempts.set(id, n);
      setTimeout(() => {
        // Повторяем, только пока строка ещё на экране.
        if (listeners.has(id)) requestVisible(id);
      }, RETRY_DELAY_MS);
    }
  };
  try {
    commands.requestPeaks(ids, "visible").catch(fail);
  } catch (e) {
    fail(e);
  }
}

function scheduleFlush() {
  if (frameHandle !== null || frameTimer !== null) return;
  if (typeof requestAnimationFrame === "function") frameHandle = requestAnimationFrame(flushVisible);
  frameTimer = setTimeout(flushVisible, FRAME_FALLBACK_MS);
}

/** Дорожка стала видимой: запросить пики, если их ещё нет. Запросы за кадр уходят одним вызовом. */
export function requestVisible(id: string): void {
  if (isKnown(id) || inflight.has(id)) return;
  pendingVisible.add(id);
  scheduleFlush();
}

const sameSet = (a: ReadonlySet<string> | null, ids: readonly string[]) => {
  if (!a || a.size !== new Set(ids).size) return false;
  return ids.every((id) => a.has(id));
};

/** Подряд неудачных фоновых запросов. */
let backgroundAttempts = 0;

function sendBackground(ids: readonly string[]) {
  const set = new Set(ids);
  sendingBackground = set;
  lastBackgroundAt = Date.now();
  const fail = (e: unknown) => {
    if (sendingBackground === set) sendingBackground = null;
    logFailure("request_peaks(background)", e);
    // Повтор того же набора через интервал, если новый не пришёл; не больше `MAX_ATTEMPTS` подряд.
    if (backgroundAttempts < MAX_ATTEMPTS) {
      backgroundAttempts++;
      setTimeout(() => {
        if (pendingBackground === null && lastBackground !== set && sendingBackground === null) requestBackground(ids);
      }, BACKGROUND_INTERVAL_MS);
    }
  };
  try {
    commands.requestPeaks([...ids], "background").then(() => {
      // Набор запоминается только после успешного ответа IPC.
      backgroundAttempts = 0;
      if (sendingBackground === set) {
        lastBackground = set;
        sendingBackground = null;
      }
    }, fail);
  } catch (e) {
    fail(e);
  }
}

/**
 * LIB-04: фоновый расчёт пиков (заменяет фоновую очередь Rust целиком). Уходит, только когда набор
 * id изменился, и не чаще раза в `BACKGROUND_INTERVAL_MS`; последнее значение досылается.
 */
export function requestBackground(ids: readonly string[]): void {
  if (pendingBackground === null && (sameSet(lastBackground, ids) || sameSet(sendingBackground, ids))) return;
  pendingBackground = ids;
  if (backgroundTimer !== null) return;
  const wait = lastBackgroundAt + BACKGROUND_INTERVAL_MS - Date.now();
  const fire = () => {
    backgroundTimer = null;
    const next = pendingBackground;
    pendingBackground = null;
    if (next && !sameSet(lastBackground, next) && !sameSet(sendingBackground, next)) sendBackground(next);
  };
  if (wait <= 0) fire();
  else backgroundTimer = setTimeout(fire, wait);
}

/**
 * Файл трека изменился или появился: забыть пики, ошибку и запрос в полёте (и точную длительность).
 * Смонтированные строки получат уведомление и перезапросят пики.
 */
export function invalidate(ids: readonly string[]): void {
  if (ids.length === 0) return;
  for (const id of ids) {
    cache.delete(id);
    failed.delete(id);
    inflight.delete(id);
    attempts.delete(id);
  }
  useTracksStore.getState().forgetExact(ids);
  for (const id of ids) notify(id);
  for (const id of ids) if (listeners.has(id)) requestVisible(id);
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
  attempts.delete(p.id);
  touch(p.id, p);
  // §9.2: пики строк на экране (есть подписчики) не вытесняются.
  if (cache.size > PEAKS_LRU_SIZE) {
    for (const key of cache.keys()) {
      if (cache.size <= PEAKS_LRU_SIZE) break;
      if (key !== p.id && !listeners.has(key)) cache.delete(key);
    }
  }
  if (p.duration !== null) useTracksStore.getState().setDurations({ [p.id]: p.duration });
  notify(p.id);
}

function onError(id: string, reason: PeaksErrorReason) {
  inflight.delete(id);
  attempts.delete(id);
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
    ready: subs.ready
      .then(() => {
        if (active !== handle) return;
        eventsReady = true;
        if (pendingVisible.size > 0) scheduleFlush();
      })
      .catch((e: unknown) => {
        if (active === handle) active = null;
        throw e;
      }),
    dispose: () => {
      if (active === handle) {
        active = null;
        eventsReady = false;
      }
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
  eventsReady = false;
  attempts.clear();
  backgroundAttempts = 0;
  lastBackground = null;
  sendingBackground = null;
  pendingBackground = null;
  lastBackgroundAt = Number.NEGATIVE_INFINITY;
  if (backgroundTimer !== null) clearTimeout(backgroundTimer);
  backgroundTimer = null;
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
