import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { keepSubscribed, RESUBSCRIBE_DELAYS_MS, type Subscriptions } from "./subscriptions";

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

function failing(): Subscriptions {
  const ready = Promise.reject(new Error("listen"));
  ready.catch(() => undefined);
  return { ready, dispose: vi.fn() };
}

it("повторяет подписку с нарастающей паузой и вызывает onReady после удачи", async () => {
  const ok: Subscriptions = { ready: Promise.resolve(), dispose: vi.fn() };
  const init = vi.fn<() => Subscriptions>()
    .mockImplementationOnce(failing)
    .mockImplementationOnce(failing)
    .mockReturnValue(ok);
  const onReady = vi.fn();
  const stop = keepSubscribed(init, onReady);
  await vi.advanceTimersByTimeAsync(0);
  expect(init).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(RESUBSCRIBE_DELAYS_MS[0]);
  expect(init).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(RESUBSCRIBE_DELAYS_MS[1] - 1);
  expect(init).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(1);
  expect(init).toHaveBeenCalledTimes(3);
  expect(onReady).toHaveBeenCalledTimes(1);
  stop();
  expect(ok.dispose).toHaveBeenCalledTimes(1);
});

it("после остановки не повторяет и не вызывает onReady", async () => {
  const init = vi.fn<() => Subscriptions>(failing);
  const onReady = vi.fn();
  const stop = keepSubscribed(init, onReady);
  await vi.advanceTimersByTimeAsync(0);
  stop();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(init).toHaveBeenCalledTimes(1);
  expect(onReady).not.toHaveBeenCalled();
});
