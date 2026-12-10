import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Waveform } from "./Waveform";
import { usePlayerStore } from "@/store/player";
import * as peaksService from "@/lib/peaksService";

vi.mock("@/ipc", () => ({
  commands: { requestPeaks: vi.fn(() => Promise.resolve(null)) },
  events: { peaksReady: { listen: vi.fn() }, peaksError: { listen: vi.fn() } },
}));

const clickWaveform = vi.fn(() => Promise.resolve());

beforeEach(() => {
  peaksService.resetForTests();
  clickWaveform.mockClear();
  usePlayerStore.setState({ trackId: null, playing: false, position: 0, duration: null, clickWaveform });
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
});
