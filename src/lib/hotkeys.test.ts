import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { commands } from "@/ipc";
import { removeEntry } from "@/lib/entryActions";
import { handleHotkey } from "@/lib/hotkeys";
import { clearHistory, startHistory } from "@/store/history";
import { usePlayerStore } from "@/store/player";
import { usePlaylistStore } from "@/store/playlist";
import { useSelectionStore } from "@/store/selection";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useToastsStore } from "@/store/toasts";

vi.mock("@/ipc", () => ({
  commands: { playerSeek: vi.fn(() => Promise.resolve()), playerToggle: vi.fn(() => Promise.resolve()) },
  events: {},
}));

const tick = () => Promise.resolve();
const playlistIds = () => usePlaylistStore.getState().entries.map((e) => e.trackId);

function press(init: KeyboardEventInit, target: EventTarget = document.body): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  Object.defineProperty(event, "target", { value: target });
  handleHotkey(event);
  return event;
}

const mod = () => (/Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent) ? { metaKey: true } : { ctrlKey: true });

let stop: () => void;
beforeEach(() => {
  vi.mocked(commands.playerSeek).mockClear();
  usePlaylistStore.setState({ entries: [], highlighted: null });
  useSetStore.setState({ setName: "Сет", sections: createDefaultSections() });
  useSelectionStore.setState({ selected: null });
  useToastsStore.setState({ toasts: [] });
  usePlayerStore.setState({ trackId: null, playing: false, loading: false, position: 0, duration: null, updatedAt: 0 });
  clearHistory();
  stop = startHistory();
});
afterEach(() => {
  stop();
  document.body.innerHTML = "";
});

describe("горячие клавиши (§6.10)", () => {
  it("KEY-03: Cmd/Ctrl+Z и Cmd/Ctrl+Shift+Z в любой раскладке (по code)", async () => {
    usePlaylistStore.getState().add(["а"]);
    await tick();
    expect(press({ key: "я", code: "KeyZ", ...mod() }).defaultPrevented).toBe(true);
    expect(playlistIds()).toEqual([]);
    press({ key: "Z", code: "KeyZ", shiftKey: true, ...mod() });
    expect(playlistIds()).toEqual(["а"]);
  });

  it("KEY-03: в поле ввода и при открытом модальном диалоге не срабатывает", async () => {
    usePlaylistStore.getState().add(["а"]);
    await tick();
    const input = document.createElement("input");
    document.body.append(input);
    press({ key: "z", code: "KeyZ", ...mod() }, input);
    expect(playlistIds()).toEqual(["а"]);
    const dialog = document.createElement("div");
    dialog.setAttribute("aria-modal", "true");
    document.body.append(dialog);
    press({ key: "z", code: "KeyZ", ...mod() });
    expect(playlistIds()).toEqual(["а"]);
  });

  it("KEY-02 и DEL-02: Delete удаляет выделенную запись, уведомление «Отменить» возвращает её", async () => {
    usePlaylistStore.getState().add(["а", "б"]);
    await tick();
    const entry = usePlaylistStore.getState().entries[0];
    if (!entry) throw new Error("нет записи");
    useSelectionStore.getState().select({ list: "playlist", entryId: entry.entryId });
    expect(press({ key: "Backspace" }).defaultPrevented).toBe(true);
    expect(playlistIds()).toEqual(["б"]);
    expect(useSelectionStore.getState().selected).toBeNull();
    const toast = useToastsStore.getState().toasts[0];
    expect(toast?.message).toBe("Удалено: «а»");
    toast?.action?.onClick();
    expect(usePlaylistStore.getState().entries.map((e) => e.entryId)).toContain(entry.entryId);
    expect(playlistIds()).toEqual(["а", "б"]);
  });

  it("KEY-02 без выделения ничего не делает", async () => {
    usePlaylistStore.getState().add(["а"]);
    await tick();
    expect(press({ key: "Delete" }).defaultPrevented).toBe(false);
    expect(playlistIds()).toEqual(["а"]);
  });

  it("KEY-05: Esc снимает выделение", () => {
    useSelectionStore.getState().select({ list: "set", entryId: "x" });
    press({ key: "Escape" });
    expect(useSelectionStore.getState().selected).toBeNull();
  });

  it("KEY-04: ←/→ перематывают играющий трек на 10 с в пределах длительности", () => {
    usePlayerStore.setState({ trackId: "/t.mp3", playing: true, position: 5, duration: 100, updatedAt: performance.now() });
    press({ key: "ArrowLeft" });
    expect(commands.playerSeek).toHaveBeenLastCalledWith(0);
    usePlayerStore.setState({ position: 95, updatedAt: performance.now() });
    press({ key: "ArrowRight" });
    expect(commands.playerSeek).toHaveBeenLastCalledWith(100);
  });

  it("KEY-04: не срабатывает на паузе, на регуляторе громкости и на дорожке", () => {
    usePlayerStore.setState({ trackId: "/t.mp3", playing: false, position: 50, duration: 100, updatedAt: performance.now() });
    press({ key: "ArrowRight" });
    usePlayerStore.setState({ playing: true });
    const range = document.createElement("input");
    range.type = "range";
    document.body.append(range);
    press({ key: "ArrowRight" }, range);
    const slider = document.createElement("div");
    slider.setAttribute("role", "slider");
    document.body.append(slider);
    press({ key: "ArrowLeft" }, slider);
    expect(commands.playerSeek).not.toHaveBeenCalled();
  });

  it("KEY-01: пробел ставит на паузу, но не перехватывается у кнопок", () => {
    usePlayerStore.setState({ trackId: "/t.mp3", playing: true });
    const button = document.createElement("button");
    document.body.append(button);
    expect(press({ key: " ", code: "Space" }, button).defaultPrevented).toBe(false);
    expect(press({ key: " ", code: "Space" }).defaultPrevented).toBe(true);
    expect(commands.playerToggle).toHaveBeenCalled();
  });
});

describe("удаление с отменой (DEL-01, DEL-02)", () => {
  it("если после удаления было другое действие, «Отменить» возвращает трек на прежнее место", async () => {
    useSetStore.getState().insertTracks("peak", ["а", "б", "в"]);
    await tick();
    const entry = useSetStore.getState().sections[4]?.entries[1];
    if (!entry) throw new Error("нет записи");
    removeEntry("set", entry.entryId);
    await tick();
    const toast = useToastsStore.getState().toasts.at(-1);
    usePlaylistStore.getState().add(["г"]);
    await tick();
    toast?.action?.onClick();
    expect(useSetStore.getState().sections[4]?.entries.map((e) => e.trackId)).toEqual(["а", "б", "в"]);
    expect(playlistIds()).toEqual(["г"]);
  });

  it("новое удаление заменяет уведомление предыдущего", async () => {
    usePlaylistStore.getState().add(["а", "б"]);
    await tick();
    for (const e of [...usePlaylistStore.getState().entries]) {
      removeEntry("playlist", e.entryId);
      await tick();
    }
    expect(useToastsStore.getState().toasts.map((t) => t.message)).toEqual(["Удалено: «б»"]);
  });

  it("«Отменить» после Cmd/Ctrl+Z не дублирует запись", async () => {
    useSetStore.getState().insertTracks("peak", ["а"]);
    await tick();
    const entry = useSetStore.getState().sections[4]?.entries[0];
    if (!entry) throw new Error("нет записи");
    removeEntry("set", entry.entryId);
    await tick();
    const toast = useToastsStore.getState().toasts.at(-1);
    press({ key: "z", code: "KeyZ", ...mod() });
    toast?.action?.onClick();
    expect(useSetStore.getState().sections[4]?.entries.map((e) => e.entryId)).toEqual([entry.entryId]);
  });
});
