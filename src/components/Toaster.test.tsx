import { act, render, screen } from "@testing-library/react";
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

  it("область role=status", () => {
    render(<Toaster />);
    expect(screen.getByRole("status")).toHaveAttribute("aria-live", "polite");
  });
});
