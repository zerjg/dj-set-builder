import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TrackRow } from "./TrackRow";
import { usePlayerStore } from "@/store/player";
import { makeTrack } from "@/test/factories";

vi.mock("@/ipc", () => ({
  commands: { requestPeaks: vi.fn(() => Promise.resolve(null)) },
  events: {},
}));

const togglePlay = vi.fn(() => Promise.resolve());
beforeEach(() => {
  togglePlay.mockClear();
  usePlayerStore.setState({ trackId: null, playing: false, loading: false, togglePlay });
});

describe("TrackRow: кнопка ▶/⏸ (TRK-03)", () => {
  it("у неактивного трека скрыта до наведения, aria-label «Играть»", async () => {
    render(<TrackRow id="a" track={makeTrack("a")} />);
    const btn = screen.getByRole("button", { name: /^Играть: / });
    expect(btn.className).toContain("opacity-0");
    expect(btn.className).toContain("group-hover:opacity-100");
    expect(btn.className).toContain("group-focus-within:opacity-100");
    await userEvent.click(btn);
    expect(togglePlay).toHaveBeenCalledWith("a");
  });

  it("у играющего трека видна всегда, «Пауза»", () => {
    usePlayerStore.setState({ trackId: "a", playing: true });
    render(<TrackRow id="a" track={makeTrack("a")} />);
    const btn = screen.getByRole("button", { name: /^Пауза: / });
    expect(btn.className).not.toContain("opacity-0");
  });

  it("у трека на паузе видна всегда, «Играть»", () => {
    usePlayerStore.setState({ trackId: "a", playing: false });
    render(<TrackRow id="a" track={makeTrack("a")} />);
    expect(screen.getByRole("button", { name: /^Играть: / }).className).not.toContain("opacity-0");
  });

  it("PLY-10: при loading у кнопки спиннер", () => {
    usePlayerStore.setState({ trackId: "a", playing: false, loading: true });
    render(<TrackRow id="a" track={makeTrack("a")} />);
    expect(screen.getByTestId("play-spinner")).toBeInTheDocument();
  });

  it("PLY-10: при loading кнопка «Отменить загрузку», клик → togglePlay", async () => {
    usePlayerStore.setState({ trackId: "a", playing: false, loading: true });
    render(<TrackRow id="a" track={makeTrack("a")} />);
    await userEvent.click(screen.getByRole("button", { name: /^Отменить загрузку: / }));
    expect(togglePlay).toHaveBeenCalledWith("a");
  });
});
