export interface Subscriptions {
  /** Резолвится, когда все подписки `listen` установлены; отклоняется, если хоть одна не удалась. */
  ready: Promise<void>;
  /** Идемпотентно снимает подписки (в том числе после позднего резолва `listen`). */
  dispose: () => void;
}

/** Общая обвязка `events.*.listen`: отписка после позднего резолва и единый `ready`. */
export function subscribeAll(listens: ReadonlyArray<() => Promise<() => void>>): Subscriptions {
  let disposed = false;
  const unlisteners: Array<() => void> = [];
  const dispose = () => {
    disposed = true;
    for (const un of unlisteners.splice(0)) un();
  };
  const ready = Promise.all(
    listens.map((listen) =>
      listen().then((un) => {
        if (disposed) un();
        else unlisteners.push(un);
      }),
    ),
  ).then(
    () => undefined,
    (e: unknown) => {
      const wasDisposed = disposed;
      dispose();
      if (wasDisposed) return;
      throw e;
    },
  );
  return { ready, dispose };
}

/** Паузы перед повторной подпиской, мс; последняя повторяется. */
export const RESUBSCRIBE_DELAYS_MS = [1000, 2000, 5000, 10000, 30000] as const;

/**
 * Держит подписку: при отказе `ready` вызывает `init` снова с нарастающей паузой, пока не
 * вызвана возвращённая функция остановки. `onReady` — после каждой удачной подписки.
 */
export function keepSubscribed(init: () => Subscriptions, onReady?: () => void): () => void {
  let stopped = false;
  let attempt = 0;
  let current: Subscriptions | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const start = () => {
    timer = null;
    if (stopped) return;
    const subs = init();
    current = subs;
    subs.ready.then(
      () => {
        if (stopped || current !== subs) return;
        attempt = 0;
        onReady?.();
      },
      () => {
        if (stopped || current !== subs) return;
        current = null;
        const delay = RESUBSCRIBE_DELAYS_MS[Math.min(attempt, RESUBSCRIBE_DELAYS_MS.length - 1)];
        attempt += 1;
        timer = setTimeout(start, delay);
      },
    );
  };
  start();
  return () => {
    stopped = true;
    if (timer !== null) clearTimeout(timer);
    current?.dispose();
    current = null;
  };
}
