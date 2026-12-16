import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { commands, events } from "@/ipc";
import { makeTrack } from "@/test/factories";
import { DEFAULT_VOLUME, interpolatedPosition, LOADING_TOAST_DELAY_MS, LOADING_TOAST_MESSAGE, usePlayerStore, VOLUME_THROTTLE_MS } from "./player";
import { useSettingsStore } from "./settings";
import { useToastsStore } from "./toasts";
import { useTracksStore } from "./tracks";

vi.mock("@/ipc", () => ({
  commands: {
    playerPlay: vi.fn(),
    playerToggle: vi.fn(),
    playerSeek: vi.fn(),
    playerStop: vi.fn(),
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
const stop = vi.mocked(commands.playerStop);
const setVol = vi.mocked(commands.playerSetVolume);

const reset = () =>
  usePlayerStore.setState({ trackId: null, playing: false, loading: false, position: 0, duration: null, updatedAt: 0, volume: DEFAULT_VOLUME });

beforeEach(() => {
  vi.clearAllMocks();
  play.mockResolvedValue(null);
  toggle.mockResolvedValue(null);
  seek.mockResolvedValue(null);
  stop.mockResolvedValue(null);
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

  it("PLY-03: клик по играющему треку — seek", async () => {
    usePlayerStore.setState({ trackId: "a", playing: true, duration: 100 });
    await usePlayerStore.getState().clickWaveform("a", 0.5);
    expect(seek).toHaveBeenCalledWith(50);
    expect(play).not.toHaveBeenCalled();
  });

  it("PLY-03: текущий трек на паузе или доигравший — play с позиции клика", async () => {
    usePlayerStore.setState({ trackId: "a", playing: false, duration: 100 });
    await usePlayerStore.getState().clickWaveform("a", 0.5);
    expect(play).toHaveBeenCalledWith("a", 50);
    expect(seek).not.toHaveBeenCalled();
  });

  it("D-20: длительность из пиков (knownDuration) приоритетнее длительности плеера", async () => {
    usePlayerStore.setState({ trackId: "a", playing: true, duration: 100 });
    await usePlayerStore.getState().clickWaveform("a", 0.5, 120);
    expect(seek).toHaveBeenCalledWith(60);
  });

  it("PLY-10: ⏸ во время загрузки — playerToggle (трек остаётся на паузе); seekCurrent — playerSeek", async () => {
    usePlayerStore.setState({ trackId: "a", loading: true });
    await usePlayerStore.getState().togglePlay("a");
    expect(toggle).toHaveBeenCalledTimes(1);
    expect(stop).not.toHaveBeenCalled();
    await usePlayerStore.getState().seekCurrent(9);
    expect(seek).toHaveBeenCalledWith(9);
  });

  it("трек сброшен во время игры без ended — тост об ошибке декодирования", () => {
    const st = usePlayerStore.getState();
    st.applyState({ trackId: "a", playing: true, loading: false, position: 1, duration: 5 });
    st.applyState({ trackId: null, playing: false, loading: false, position: null, duration: null });
    expect(useToastsStore.getState().toasts[0]?.message).toBe("Воспроизведение прервано");
  });

  it("сброс после паузы или ended — без тоста", () => {
    const st = usePlayerStore.getState();
    st.applyState({ trackId: "a", playing: true, loading: false, position: 1, duration: 5 });
    st.applyEnded({ trackId: "a" });
    st.applyState({ trackId: null, playing: false, loading: false, position: null, duration: null });
    expect(useToastsStore.getState().toasts).toHaveLength(0);
  });

  it("seekTo: играющий — seek, иначе play", async () => {
    usePlayerStore.setState({ trackId: "a", playing: true });
    await usePlayerStore.getState().seekTo("a", 7);
    expect(seek).toHaveBeenCalledWith(7);
    await usePlayerStore.getState().seekTo("b", 3);
    expect(play).toHaveBeenCalledWith("b", 3);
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
    usePlayerStore.getState().applyState({ trackId: "a", playing: true, loading: false, position: 3, duration: 10 });
    expect(usePlayerStore.getState()).toMatchObject({ trackId: "a", playing: true, position: 3, duration: 10, updatedAt: 1234 });
    expect(usePlayerStore.getState().loading).toBe(false);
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

  it("superseded — без тоста", async () => {
    play.mockRejectedValue({ code: "superseded", message: "устарел" });
    await usePlayerStore.getState().togglePlay("x");
    expect(useToastsStore.getState().toasts).toHaveLength(0);
  });

  it("PLY-10: тост «Загрузка трека…» после 0,5 с и снятие по loading=false", () => {
    vi.useFakeTimers();
    const st = usePlayerStore.getState();
    st.applyState({ trackId: "a", playing: false, loading: true, position: 0, duration: null });
    expect(usePlayerStore.getState().loading).toBe(true);
    vi.advanceTimersByTime(LOADING_TOAST_DELAY_MS - 10);
    expect(useToastsStore.getState().toasts).toHaveLength(0);
    vi.advanceTimersByTime(20);
    expect(useToastsStore.getState().toasts[0]?.message).toBe(LOADING_TOAST_MESSAGE);
    vi.advanceTimersByTime(60_000); // не исчезает сам
    expect(useToastsStore.getState().toasts).toHaveLength(1);
    st.applyState({ trackId: "a", playing: true, loading: false, position: 0, duration: 5 });
    expect(useToastsStore.getState().toasts).toHaveLength(0);
  });

  it("PLY-10: быстрая загрузка тост не показывает; смена трека снимает тост", () => {
    vi.useFakeTimers();
    const st = usePlayerStore.getState();
    st.applyState({ trackId: "a", playing: false, loading: true, position: 0, duration: null });
    vi.advanceTimersByTime(100);
    st.applyState({ trackId: "a", playing: true, loading: false, position: 0, duration: 5 });
    vi.advanceTimersByTime(1000);
    expect(useToastsStore.getState().toasts).toHaveLength(0);
    st.applyState({ trackId: "b", playing: false, loading: true, position: 0, duration: null });
    vi.advanceTimersByTime(600);
    expect(useToastsStore.getState().toasts).toHaveLength(1);
    st.applyState({ trackId: "c", playing: true, loading: false, position: 0, duration: 5 });
    expect(useToastsStore.getState().toasts).toHaveLength(0);
  });

  it("D-18: старт с системным устройством; init отправляет громкость", async () => {
    expect(useSettingsStore.getState().audioDevice).toBeNull();
    for (const ev of [events.playerState, events.playerEnded, events.playerDeviceLost]) {
      vi.mocked(ev.listen).mockResolvedValue(() => undefined);
    }
    const h = usePlayerStore.getState().init();
    await h.ready;
    expect(setVol).toHaveBeenCalledWith(DEFAULT_VOLUME);
    h.dispose();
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
    handlers[0]?.({ payload: { trackId: "z", playing: true, loading: false, position: 1, duration: 5 } });
    expect(usePlayerStore.getState().trackId).toBe("z");
    h.dispose();
    expect(un).toHaveBeenCalledTimes(3);
  });
});
