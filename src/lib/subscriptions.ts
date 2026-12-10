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
