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

  it("фоновый запрос пропускает известные", () => {
    onReady({ payload: peaks("a") });
    svc.requestBackground(["a", "b", "c"]);
    expect(req).toHaveBeenCalledWith(["b", "c"], "background");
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
