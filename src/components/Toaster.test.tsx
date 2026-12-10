import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Toaster } from "./Toaster";
import { pushToast, useToastsStore } from "@/store/toasts";

beforeEach(() => {
  useToastsStore.setState({ toasts: [] });
});
afterEach(() => vi.useRealTimers());

describe("Toaster", () => {
  it("показывает и убирает через 5 с", async () => {
    vi.useFakeTimers();
    render(<Toaster />);
    act(() => void pushToast({ message: "Привет" }));
    expect(screen.getByText("Привет")).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(4900));
    expect(screen.getByText("Привет")).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(screen.queryByText("Привет")).toBeNull();
  });

  it("кнопка действия вызывает обработчик и закрывает тост", async () => {
    const onClick = vi.fn();
    render(<Toaster />);
    act(() => void pushToast({ message: "Удалено", action: { label: "Отменить", onClick }, timeoutMs: 0 }));
    await userEvent.click(screen.getByRole("button", { name: "Отменить" }));
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("Удалено")).toBeNull();
  });

  it("info — role=status, error — role=alert", () => {
    render(<Toaster />);
    act(() => void pushToast({ message: "i" }));
    act(() => void pushToast({ message: "e", kind: "error" }));
    expect(screen.getByRole("status")).toHaveTextContent("i");
    expect(screen.getByRole("alert")).toHaveTextContent("e");
  });

  it("одинаковый текст не дублируется, таймер продлевается", async () => {
    vi.useFakeTimers();
    render(<Toaster />);
    act(() => void pushToast({ message: "Один" }));
    await act(() => vi.advanceTimersByTimeAsync(4000));
    act(() => void pushToast({ message: "Один" }));
    expect(screen.getAllByText("Один")).toHaveLength(1);
    await act(() => vi.advanceTimersByTimeAsync(4000));
    expect(screen.getByText("Один")).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(1500));
    expect(screen.queryByText("Один")).toBeNull();
  });

  it("не больше 4 тостов", () => {
    render(<Toaster />);
    for (let i = 0; i < 6; i++) act(() => void pushToast({ message: `m${i}`, timeoutMs: 0 }));
    expect(screen.queryByText("m0")).toBeNull();
    expect(screen.queryByText("m1")).toBeNull();
    expect(screen.getByText("m5")).toBeInTheDocument();
    expect(useToastsStore.getState().toasts).toHaveLength(4);
  });

  it("лимит: сначала вытесняются тосты с таймером, постоянные — последними", () => {
    render(<Toaster />);
    act(() => void pushToast({ message: "постоянный", timeoutMs: 0 }));
    for (let i = 0; i < 4; i++) act(() => void pushToast({ message: `t${i}` }));
    expect(screen.getByText("постоянный")).toBeInTheDocument();
    expect(screen.queryByText("t0")).toBeNull();
    expect(useToastsStore.getState().toasts).toHaveLength(4);
  });

  it("таймер на паузе при наведении", async () => {
    vi.useFakeTimers();
    render(<Toaster />);
    act(() => void pushToast({ message: "Пауза" }));
    const el = screen.getByText("Пауза");
    fireEvent.mouseEnter(el.parentElement as HTMLElement);
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(screen.getByText("Пауза")).toBeInTheDocument();
    fireEvent.mouseLeave(el.parentElement as HTMLElement);
    await act(() => vi.advanceTimersByTimeAsync(5100));
    expect(screen.queryByText("Пауза")).toBeNull();
  });
});
