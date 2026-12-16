import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { commands, events } from "@/ipc";
import type { Peaks } from "@/ipc";
import { makeTrack } from "@/test/factories";
import { useTracksStore } from "@/store/tracks";
import * as svc from "./peaksService";

vi.mock("@/ipc", () => ({
  commands: { requestPeaks: vi.fn() },
  events: { peaksReady: { listen: vi.fn() }, peaksError: { listen: vi.fn() } },
}));

const req = vi.mocked(commands.requestPeaks);
let onReady: (e: { payload: Peaks }) => void;
let onError: (e: { payload: { id: string; reason: "decode" } }) => void;

const peaks = (id: string, duration: number | null = null): Peaks => ({ id, peaks: [-10, 10], duration });

beforeEach(async () => {
  vi.useFakeTimers();
  svc.resetForTests();
  req.mockReset();
  req.mockResolvedValue(null);
  vi.mocked(events.peaksReady.listen).mockImplementation(((cb: typeof onReady) => {
    onReady = cb;
    return Promise.resolve(() => undefined);
  }) as never);
  vi.mocked(events.peaksError.listen).mockImplementation(((cb: typeof onError) => {
    onError = cb;
    return Promise.resolve(() => undefined);
  }) as never);
  await svc.init().ready;
  useTracksStore.setState({ tracks: {} });
});
afterEach(() => {
  svc.resetForTests();
  vi.useRealTimers();
});

describe("peaksService", () => {
  it("сбой фонового запроса повторяется через интервал, не больше трёх раз подряд", async () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    req.mockRejectedValue(new Error("ipc"));
    svc.requestBackground(["a"]);
    expect(req).toHaveBeenCalledTimes(1);
    for (let i = 0; i < 5; i++) await vi.advanceTimersByTimeAsync(svc.BACKGROUND_INTERVAL_MS);
    expect(req).toHaveBeenCalledTimes(1 + svc.MAX_ATTEMPTS);
    spy.mockRestore();
  });

  it("батчит видимые за кадр в один вызов", () => {
    svc.requestVisible("a");
    svc.requestVisible("b");
    svc.requestVisible("a");
    expect(req).not.toHaveBeenCalled();
    vi.advanceTimersByTime(100);
    expect(req).toHaveBeenCalledTimes(1);
    expect(req).toHaveBeenCalledWith(["a", "b"], "visible");
  });

  it("не запрашивает известные и уже запрошенные", () => {
    onReady({ payload: peaks("a") });
    svc.requestVisible("a");
    svc.requestVisible("b");
    vi.advanceTimersByTime(100);
    expect(req).toHaveBeenCalledWith(["b"], "visible");
    svc.requestVisible("b"); // в полёте
    vi.advanceTimersByTime(100);
    expect(req).toHaveBeenCalledTimes(1);
  });

  it("фоновый запрос: только при смене набора, не чаще раза в 2 с, последнее досылается", () => {
    vi.setSystemTime(10_000);
    svc.requestBackground(["a", "b"]);
    expect(req).toHaveBeenCalledTimes(1);
    expect(req).toHaveBeenLastCalledWith(["a", "b"], "background");
    svc.requestBackground(["b", "a"]); // тот же набор
    vi.advanceTimersByTime(5000);
    expect(req).toHaveBeenCalledTimes(1);
    svc.requestBackground(["a", "b", "c"]);
    expect(req).toHaveBeenCalledTimes(2); // прошло > 2 с
    svc.requestBackground(["a", "b", "c", "d"]);
    svc.requestBackground(["a", "b", "c", "d", "e"]);
    expect(req).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(svc.BACKGROUND_INTERVAL_MS);
    expect(req).toHaveBeenCalledTimes(3);
    expect(req).toHaveBeenLastCalledWith(["a", "b", "c", "d", "e"], "background");
  });

  it("LRU не вытесняет пики подписанных строк", () => {
    const un = svc.subscribePeaks("keep", () => undefined);
    onReady({ payload: peaks("keep") });
    for (let i = 0; i < svc.PEAKS_LRU_SIZE + 50; i++) onReady({ payload: peaks(`t${i}`) });
    expect(svc.peekPeaks("keep")).toBeDefined();
    expect(svc.peekPeaks("t0")).toBeUndefined();
    un();
  });

  it("invalidate сбрасывает пики, ошибку и точную длительность, уведомляет строки", () => {
    useTracksStore.setState({ tracks: { a: makeTrack("a", { duration: 100 }) } });
    onReady({ payload: peaks("a", 50) });
    onError({ payload: { id: "b", reason: "decode" } });
    const cb = vi.fn();
    svc.subscribePeaks("a", cb);
    svc.invalidate(["a", "b"]);
    expect(svc.peekPeaks("a")).toBeUndefined();
    expect(svc.peaksFailure("b")).toBeUndefined();
    expect(cb).toHaveBeenCalled();
    useTracksStore.getState().upsertTracks([makeTrack("a", { duration: 77 })]);
    vi.advanceTimersByTime(200);
    expect(useTracksStore.getState().tracks.a?.duration).toBe(77);
  });

  it("invalidate: смонтированная строка с ошибкой перезапрашивает пики", () => {
    svc.subscribePeaks("a", () => undefined);
    onError({ payload: { id: "a", reason: "decode" } });
    svc.invalidate(["a"]);
    vi.advanceTimersByTime(100);
    expect(req).toHaveBeenCalledWith(["a"], "visible");
  });

  it("фоновый набор не запоминается после отказа IPC", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.setSystemTime(100_000);
    req.mockRejectedValueOnce({ code: "internal", message: "x" });
    svc.requestBackground(["a"]);
    await vi.advanceTimersByTimeAsync(0);
    svc.requestBackground(["a"]);
    await vi.advanceTimersByTimeAsync(svc.BACKGROUND_INTERVAL_MS + 10);
    expect(req).toHaveBeenCalledTimes(2);
  });

  it("отклонённый visible-запрос повторяется через 2 с, максимум 3 попытки", async () => {
    req.mockRejectedValue({ code: "internal", message: "x" });
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    svc.subscribePeaks("a", () => undefined);
    svc.requestVisible("a");
    for (let i = 0; i < 6; i++) await vi.advanceTimersByTimeAsync(2100);
    expect(req).toHaveBeenCalledTimes(3);
  });

  it("запросы видимых ждут ready подписки", async () => {
    svc.resetForTests();
    let resolve!: (f: () => void) => void;
    vi.mocked(events.peaksReady.listen).mockImplementation((() => new Promise((r) => (resolve = r))) as never);
    const h = svc.init();
    svc.requestVisible("a");
    vi.advanceTimersByTime(100);
    expect(req).not.toHaveBeenCalled();
    resolve(() => undefined);
    await h.ready;
    vi.advanceTimersByTime(100);
    expect(req).toHaveBeenCalledWith(["a"], "visible");
  });

  it("LRU вытесняет самые старые", () => {
    for (let i = 0; i < svc.PEAKS_LRU_SIZE + 1; i++) onReady({ payload: peaks(`t${i}`) });
    expect(svc.peekPeaks("t0")).toBeUndefined();
    expect(svc.peekPeaks("t1")).toBeDefined();
    expect(svc.peekPeaks(`t${svc.PEAKS_LRU_SIZE}`)).toBeDefined();
  });

  it("peaks:error запоминается, retry разрешает повтор", () => {
    onError({ payload: { id: "a", reason: "decode" } });
    expect(svc.peaksFailure("a")).toBe("decode");
    svc.requestVisible("a");
    vi.advanceTimersByTime(100);
    expect(req).not.toHaveBeenCalled();
    svc.retry("a");
    vi.advanceTimersByTime(100);
    expect(req).toHaveBeenCalledWith(["a"], "visible");
  });

  it("peaks:ready обновляет длительность и уведомляет подписчиков", () => {
    useTracksStore.setState({ tracks: { a: makeTrack("a", { duration: 100 }) } });
    const cb = vi.fn();
    const un = svc.subscribePeaks("a", cb);
    onReady({ payload: peaks("a", 123.4) });
    expect(cb).toHaveBeenCalled();
    vi.advanceTimersByTime(200);
    expect(useTracksStore.getState().tracks.a?.duration).toBe(123.4);
    un();
    onReady({ payload: peaks("a") });
    expect(cb).toHaveBeenCalledTimes(1);
  });
});
