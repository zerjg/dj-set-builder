import { events } from "@/ipc";
import type { Peaks } from "@/ipc";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { WaveformWidthContext } from "@/lib/waveformWidth";
import { Waveform } from "./Waveform";
import { usePlayerStore } from "@/store/player";
import * as peaksService from "@/lib/peaksService";

vi.mock("@/ipc", () => ({
  commands: { requestPeaks: vi.fn(() => Promise.resolve(null)) },
  events: { peaksReady: { listen: vi.fn() }, peaksError: { listen: vi.fn() } },
}));

const clickWaveform = vi.fn(() => Promise.resolve());
const seekTo = vi.fn(() => Promise.resolve());
const seekCurrent = vi.fn(() => Promise.resolve());
const togglePlay = vi.fn(() => Promise.resolve());

beforeEach(() => {
  peaksService.resetForTests();
  clickWaveform.mockClear();
  seekTo.mockClear();
  seekCurrent.mockClear();
  togglePlay.mockClear();
  usePlayerStore.setState({ trackId: null, playing: false, loading: false, position: 0, duration: null, clickWaveform, seekTo, seekCurrent, togglePlay });
});

const mockRect = (el: HTMLElement) =>
  vi.spyOn(el, "getBoundingClientRect").mockReturnValue({ left: 100, width: 200, top: 0, right: 300, bottom: 28, height: 28, x: 100, y: 0, toJSON: () => ({}) });

describe("Waveform", () => {
  it("при монтировании запрашивает пики", () => {
    const spy = vi.spyOn(peaksService, "requestVisible");
    render(<Waveform id="a" />);
    expect(spy).toHaveBeenCalledWith("a");
  });

  it("заглушка до пиков; клик работает (25%)", () => {
    render(<Waveform id="a" duration={200} />);
    expect(screen.getByTestId("waveform-placeholder")).toBeInTheDocument();
    const w = screen.getByRole("slider", { name: "Позиция трека a" });
    mockRect(w);
    fireEvent.click(w, { clientX: 150 });
    expect(clickWaveform).toHaveBeenCalledWith("a", 0.25, 200);
  });

  it("pointerdown не всплывает, есть data-no-dnd", () => {
    const parent = vi.fn();
    render(
      <div onPointerDown={parent}>
        <Waveform id="a" />
      </div>,
    );
    const w = screen.getByRole("slider");
    expect(w).toHaveAttribute("data-no-dnd");
    fireEvent.pointerDown(w);
    expect(parent).not.toHaveBeenCalled();
  });

  it("aria-valuenow у текущего трека; у остальных 0", () => {
    usePlayerStore.setState({ trackId: "a", position: 12.7, duration: 60 });
    render(
      <>
        <Waveform id="a" />
        <Waveform id="b" />
      </>,
    );
    const [a, b] = screen.getAllByRole("slider");
    expect(a).toHaveAttribute("aria-valuenow", "12");
    expect(a).toHaveAttribute("aria-valuemax", "60");
    expect(b).toHaveAttribute("aria-valuenow", "0");
  });

  it("подсказка времени при наведении", () => {
    render(<Waveform id="a" duration={200} />);
    const w = screen.getByRole("slider");
    mockRect(w);
    Object.defineProperty(w, "clientWidth", { value: 200, configurable: true });
    fireEvent.mouseMove(w, { clientX: 200 });
    expect(screen.getByTestId("waveform-hover-time")).toHaveTextContent("1:40");
    fireEvent.mouseLeave(w);
    expect(screen.queryByTestId("waveform-hover-time")).toBeNull();
  });

  it("Enter/Space: togglePlay с preventDefault и stopPropagation", () => {
    const parent = vi.fn();
    render(
      // eslint-disable-next-line jsx-a11y/no-static-element-interactions
      <div onKeyDown={parent}>
        <Waveform id="a" />
      </div>,
    );
    const w = screen.getByRole("slider");
    expect(fireEvent.keyDown(w, { key: " " })).toBe(false);
    fireEvent.keyDown(w, { key: "Enter" });
    expect(togglePlay).toHaveBeenCalledTimes(2);
    expect(parent).not.toHaveBeenCalled();
  });

  it("стрелки и Home/End у текущего трека; у чужого — ничего", () => {
    usePlayerStore.setState({ trackId: "a", playing: false, position: 20, duration: 100, updatedAt: 0 });
    render(
      <>
        <Waveform id="a" />
        <Waveform id="b" duration={100} />
      </>,
    );
    const [a, b] = screen.getAllByRole("slider") as [HTMLElement, HTMLElement];
    fireEvent.keyDown(a, { key: "ArrowRight" });
    expect(seekCurrent).toHaveBeenLastCalledWith(30);
    fireEvent.keyDown(a, { key: "ArrowLeft" });
    expect(seekCurrent).toHaveBeenLastCalledWith(10);
    fireEvent.keyDown(a, { key: "Home" });
    expect(seekCurrent).toHaveBeenLastCalledWith(0);
    fireEvent.keyDown(a, { key: "End" });
    expect(seekCurrent).toHaveBeenLastCalledWith(100);
    expect(seekTo).not.toHaveBeenCalled();
    seekCurrent.mockClear();
    fireEvent.keyDown(b, { key: "ArrowRight" });
    expect(seekCurrent).not.toHaveBeenCalled();
  });

  it("перезапрашивает пики, если они пропали (invalidate)", async () => {
    let ready!: (e: { payload: Peaks }) => void;
    vi.mocked(events.peaksReady.listen).mockImplementation(((cb: typeof ready) => {
      ready = cb;
      return Promise.resolve(() => undefined);
    }) as never);
    vi.mocked(events.peaksError.listen).mockResolvedValue(() => undefined);
    await peaksService.init().ready;
    const spy = vi.spyOn(peaksService, "requestVisible");
    render(<Waveform id="a" />);
    act(() => ready({ payload: { id: "a", peaks: [-1, 1], duration: 10 } }));
    spy.mockClear();
    act(() => peaksService.invalidate(["a"]));
    expect(spy).toHaveBeenCalledWith("a");
  });

  it("ширина из провайдера списка минус inset", () => {
    const { container } = render(
      <WaveformWidthContext.Provider value={300}>
        <Waveform id="a" inset={16} />
      </WaveformWidthContext.Provider>,
    );
    expect(container.querySelector("canvas")?.width).toBe(284);
  });
});
