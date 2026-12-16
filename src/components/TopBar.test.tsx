import { Profiler } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createDefaultSections, useSetStore } from "@/store/set";
import { TopBar } from "./TopBar";

const originalSetSetName = useSetStore.getState().setSetName;

beforeEach(() => {
  useSetStore.setState({ setName: "Мой сет", sections: createDefaultSections(), setSetName: originalSetSetName });
});

afterEach(() => {
  vi.restoreAllMocks();
  useSetStore.setState({ setSetName: originalSetSetName });
});

const startEdit = async () => {
  await userEvent.click(screen.getByTitle("Мой сет"));
  return screen.getByRole("textbox", { name: "Название сета" });
};

describe("TopBar", () => {
  it("показывает 0:00", () => {
    render(<TopBar />);
    expect(screen.getByText("0:00")).toBeInTheDocument();
  });

  it("Enter сохраняет с trim", async () => {
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "  Новый  {Enter}");
    expect(useSetStore.getState().setName).toBe("Новый");
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("Esc отменяет", async () => {
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "Другое{Escape}");
    expect(useSetStore.getState().setName).toBe("Мой сет");
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("пустое значение не сохраняется", async () => {
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "{Enter}");
    expect(useSetStore.getState().setName).toBe("Мой сет");
  });

  it("blur сохраняет", async () => {
    render(
      <>
        <TopBar />
        <button type="button">другой</button>
      </>,
    );
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "Через blur");
    await userEvent.click(screen.getByRole("button", { name: "другой" }));
    expect(useSetStore.getState().setName).toBe("Через blur");
    expect(screen.getByRole("button", { name: "другой" })).toHaveFocus();
  });

  it("Esc не сохраняет, и последующий клик по другому элементу название не меняет", async () => {
    render(
      <>
        <TopBar />
        <button type="button">другой</button>
      </>,
    );
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "Другое{Escape}");
    expect(useSetStore.getState().setName).toBe("Мой сет");
    expect(screen.queryByRole("textbox")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "другой" }));
    expect(useSetStore.getState().setName).toBe("Мой сет");
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it.each([
    ["Enter", "{Enter}"],
    ["Space", " "],
  ])("редактирование открывается по %s на кнопке названия", async (_name, key) => {
    const user = userEvent.setup();
    render(<TopBar />);
    await user.tab();
    expect(screen.getByRole("button", { name: "Файл" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: /Название сета/ })).toHaveFocus();
    await user.keyboard(key);
    expect(screen.getByRole("textbox", { name: "Название сета" })).toHaveFocus();
  });

  it("Tab по шапке не открывает редактирование", async () => {
    render(<TopBar />);
    await userEvent.tab();
    await userEvent.tab();
    expect(screen.getByRole("button", { name: /Название сета/ })).toHaveFocus();
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
  });

  it("Enter: setSetName ровно один раз, фокус на кнопке названия", async () => {
    const spy = vi.fn(originalSetSetName);
    useSetStore.setState({ setSetName: spy });
    render(<TopBar />);
    const input = await startEdit();
    await userEvent.clear(input);
    await userEvent.type(input, "Один раз{Enter}");
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenCalledWith("Один раз");
    expect(screen.getByRole("button", { name: /Название сета/ })).toHaveFocus();
  });

  it("Enter и blur до перерисовки (WebView2): setSetName один раз", async () => {
    const spy = vi.fn(originalSetSetName);
    useSetStore.setState({ setSetName: spy });
    render(<TopBar />);
    const input = await startEdit();
    fireEvent.change(input, { target: { value: "Новое" } });
    act(() => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      input.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    });
    expect(spy).toHaveBeenCalledTimes(1);
    expect(useSetStore.getState().setName).toBe("Новое");
  });

  it("IME: Enter/Esc во время композиции не завершают редактирование", async () => {
    render(<TopBar />);
    const input = await startEdit();
    fireEvent.keyDown(input, { key: "Enter", isComposing: true });
    fireEvent.keyDown(input, { key: "Escape", keyCode: 229 });
    expect(screen.getByRole("textbox", { name: "Название сета" })).toBeInTheDocument();
  });

  it("Enter и Esc в поле не всплывают", async () => {
    const onKey = vi.fn();
    document.addEventListener("keydown", onKey);
    try {
      render(<TopBar />);
      const input = await startEdit();
      await userEvent.type(input, "{Enter}");
      expect(onKey).not.toHaveBeenCalled();
      await userEvent.click(screen.getByRole("button", { name: /Название сета/ }));
      await userEvent.keyboard("{Escape}");
      expect(onKey).not.toHaveBeenCalled();
    } finally {
      document.removeEventListener("keydown", onKey);
    }
  });
});

describe("TopBar: Σ по реестру треков", () => {
  it("суммирует длительности записей сета", async () => {
    const { useTracksStore } = await import("@/store/tracks");
    useTracksStore.setState({
      tracks: {
        a: { id: "a", path: "a", size: 0, mtime: 0, source: "library", title: null, artist: null, duration: 90, bpm: null, key: null, status: "ok" },
      },
    });
    const sections = createDefaultSections();
    sections[0]!.entries = [
      { entryId: "1", trackId: "a" },
      { entryId: "2", trackId: "a" },
    ];
    useSetStore.setState({ sections });
    render(<TopBar />);
    expect(screen.getByText("3:00")).toBeInTheDocument();
    useTracksStore.setState({ tracks: {} });
  });

  it("не перерисовывается, если сумма не изменилась", async () => {
    const { useTracksStore } = await import("@/store/tracks");
    const mk = (id: string, duration: number | null) => ({
      id, path: id, size: 0, mtime: 0, source: "library" as const, title: null, artist: null, duration, bpm: null, key: null, status: "ok" as const,
    });
    useTracksStore.setState({ tracks: { a: mk("a", 90) } });
    const sections = createDefaultSections();
    sections[0]!.entries = [{ entryId: "1", trackId: "a" }];
    useSetStore.setState({ sections });
    const onRender = vi.fn();
    render(
      <Profiler id="top" onRender={onRender}>
        <TopBar />
      </Profiler>,
    );
    const before = onRender.mock.calls.length;
    act(() => useTracksStore.setState({ tracks: { a: mk("a", 90), z: mk("z", 10) } })); // посторонний трек
    act(() => useTracksStore.setState({ tracks: { a: { ...mk("a", 90), title: "T" }, z: mk("z", 10) } })); // теги
    expect(onRender.mock.calls.length).toBe(before);
    act(() => useTracksStore.setState({ tracks: { a: mk("a", 100) } }));
    expect(onRender.mock.calls.length).toBe(before + 1);
    expect(screen.getByText("1:40")).toBeInTheDocument();
    useTracksStore.setState({ tracks: {} });
  });
});
