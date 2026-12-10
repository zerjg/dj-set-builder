import { useSyncExternalStore } from "react";

// Одна подписка на смену devicePixelRatio на всё приложение (перенос окна на другой монитор, масштаб).
const subscribers = new Set<() => void>();
let mql: MediaQueryList | null = null;

function listen() {
  if (typeof window.matchMedia !== "function") return;
  mql = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
  mql.addEventListener("change", onChange, { once: true });
}

function onChange() {
  mql = null;
  listen(); // запрос привязан к значению dpr: после срабатывания подписываемся заново
  for (const cb of [...subscribers]) cb();
}

function subscribe(cb: () => void) {
  if (subscribers.size === 0) listen();
  subscribers.add(cb);
  return () => {
    subscribers.delete(cb);
    if (subscribers.size === 0 && mql) {
      mql.removeEventListener("change", onChange);
      mql = null;
    }
  };
}

export function useDevicePixelRatio(): number {
  return useSyncExternalStore(subscribe, () => window.devicePixelRatio || 1);
}
