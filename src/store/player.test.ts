import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { commands, events } from "@/ipc";
import { makeTrack } from "@/test/factories";
import { DEFAULT_VOLUME, interpolatedPosition, usePlayerStore, VOLUME_THROTTLE_MS } from "./player";
import { useSettingsStore } from "./settings";
import { useToastsStore } from "./toasts";
import { useTracksStore } from "./tracks";

vi.mock("@/ipc", () => ({
  commands: {
    playerPlay: vi.fn(),
    playerToggle: vi.fn(),
    playerSeek: vi.fn(),
    playerSetVolume: vi.fn(),
    setAudioDevice: vi.fn(),
  },
  events: {
    playerState: { listen: vi.fn() },
    playerEnded: { listen: vi.fn() },
    playerDeviceLost: { listen: vi.fn() },
  },
}));

const play = vi.mocked(commands.playerPlay);
const toggle = vi.mocked(commands.playerToggle);
const seek = vi.mocked(commands.playerSeek);
const setVol = vi.mocked(commands.playerSetVolume);

const reset = () =>
  usePlayerStore.setState({ trackId: null, playing: false, position: 0, duration: null, updatedAt: 0, volume: DEFAULT_VOLUME });

beforeEach(() => {
  vi.clearAllMocks();
  play.mockResolvedValue(null);
  toggle.mockResolvedValue(null);
  seek.mockResolvedValue(null);
  setVol.mockResolvedValue(null);
  reset();
  useToastsStore.setState({ toasts: [] });
  useTracksStore.setState({ tracks: {} });
  useSettingsStore.setState({ audioDevice: null });
});
afterEach(() => vi.useRealTimers());

describe("player store", () => {
  it("PLY-09: при запуске остановлен", () => {
    const s = usePlayerStore.getState();
    expect(s.trackId).toBeNull();
    expect(s.playing).toBe(false);
  });

  it("клик по другому треку: play с позиции клика", async () => {
    await usePlayerStore.getState().clickWaveform("a", 0.25, 200);
    expect(play).toHaveBeenCalledWith("a", 50);
  });

  it("клик по текущему треку: seek, пауза остаётся", async () => {
    usePlayerStore.setState({ trackId: "a", playing: false, duration: 100 });
    await usePlayerStore.getState().clickWaveform("a", 0.5, 999);
    expect(seek).toHaveBeenCalledWith(50);
    expect(play).not.toHaveBeenCalled();
    expect(toggle).not.toHaveBeenCalled();
  });

  it("неизвестная длительность: play с 0", async () => {
    await usePlayerStore.getState().clickWaveform("a", 0.7, null);
    expect(play).toHaveBeenCalledWith("a", 0);
  });

  it("длительность из реестра, если не передана", async () => {
    useTracksStore.setState({ tracks: { a: makeTrack("a", { duration: 100 }) } });
    await usePlayerStore.getState().clickWaveform("a", 0.1);
    expect(play).toHaveBeenCalledWith("a", 10);
  });

  it("togglePlay: текущий — toggle, другой — play с 0", async () => {
    usePlayerStore.setState({ trackId: "a" });
    await usePlayerStore.getState().togglePlay("a");
    expect(toggle).toHaveBeenCalledTimes(1);
    await usePlayerStore.getState().togglePlay("b");
    expect(play).toHaveBeenCalledWith("b", 0);
  });

  it("player:state и player:ended применяются", () => {
    vi.spyOn(performance, "now").mockReturnValue(1234);
    usePlayerStore.getState().applyState({ trackId: "a", playing: true, position: 3, duration: 10 });
    expect(usePlayerStore.getState()).toMatchObject({ trackId: "a", playing: true, position: 3, duration: 10, updatedAt: 1234 });
    usePlayerStore.getState().applyEnded({ trackId: "a" });
    expect(usePlayerStore.getState()).toMatchObject({ trackId: "a", playing: false, position: 10 });
  });

  it("player:ended чужого трека игнорируется", () => {
    usePlayerStore.setState({ trackId: "a", playing: true });
    usePlayerStore.getState().applyEnded({ trackId: "b" });
    expect(usePlayerStore.getState().playing).toBe(true);
  });

  it("interpolatedPosition", () => {
    const base = { playing: true, position: 5, duration: 10, updatedAt: 1000 };
    expect(interpolatedPosition(base, 3000)).toBe(7);
    expect(interpolatedPosition(base, 20000)).toBe(10);
    expect(interpolatedPosition({ ...base, playing: false }, 3000)).toBe(5);
    expect(interpolatedPosition({ ...base, duration: null }, 20000)).toBe(24);
  });

  it("громкость: сразу в стор, в Rust с троттлингом", () => {
    vi.useFakeTimers();
    const { setVolume } = usePlayerStore.getState();
    setVolume(0.1);
    setVolume(0.2);
    setVolume(0.3);
    expect(usePlayerStore.getState().volume).toBe(0.3);
    expect(setVol).toHaveBeenCalledTimes(1);
    expect(setVol).toHaveBeenLastCalledWith(0.1);
    vi.advanceTimersByTime(VOLUME_THROTTLE_MS);
    expect(setVol).toHaveBeenCalledTimes(2);
    expect(setVol).toHaveBeenLastCalledWith(0.3);
    vi.advanceTimersByTime(VOLUME_THROTTLE_MS * 2);
    expect(setVol).toHaveBeenCalledTimes(2);
  });

  it("ошибка команды — тост", async () => {
    play.mockRejectedValue({ code: "notFound", message: "Файл не найден" });
    await usePlayerStore.getState().togglePlay("x");
    const [t] = useToastsStore.getState().toasts;
    expect(t).toMatchObject({ kind: "error", message: "Файл не найден" });
  });

  it("device-lost: тост и сброс устройства", () => {
    useSettingsStore.setState({ audioDevice: "USB" });
    usePlayerStore.getState().applyDeviceLost({ name: "USB" });
    expect(useToastsStore.getState().toasts[0]?.message).toBe(
      "Аудиоустройство «USB» недоступно, звук переключён на системный выход",
    );
    expect(useSettingsStore.getState().audioDevice).toBeNull();
  });

  it("init подписывается и dispose снимает подписки", async () => {
    const un = vi.fn();
    const handlers: Array<(e: { payload: unknown }) => void> = [];
    for (const ev of [events.playerState, events.playerEnded, events.playerDeviceLost]) {
      vi.mocked(ev.listen).mockImplementation(((cb: (e: { payload: unknown }) => void) => {
        handlers.push(cb);
        return Promise.resolve(un);
      }) as never);
    }
    const h = usePlayerStore.getState().init();
    await h.ready;
    handlers[0]?.({ payload: { trackId: "z", playing: true, position: 1, duration: 5 } });
    expect(usePlayerStore.getState().trackId).toBe("z");
    h.dispose();
    expect(un).toHaveBeenCalledTimes(3);
  });
});
