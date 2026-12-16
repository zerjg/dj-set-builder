import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ErrorBoundary } from "./ErrorBoundary";

function Broken(): never {
  throw new Error("сломалось");
}

describe("ErrorBoundary", () => {
  it("сбой отрисовки показывает сообщение и кнопку перезагрузки", () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<ErrorBoundary><Broken /></ErrorBoundary>);
    expect(screen.getByRole("alert")).toHaveTextContent("сломалось");
    expect(screen.getByRole("button", { name: "Перезагрузить окно" })).toBeInTheDocument();
    spy.mockRestore();
  });
});
