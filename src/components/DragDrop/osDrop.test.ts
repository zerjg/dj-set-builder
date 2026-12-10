import { describe, expect, it } from "vitest";
import { createDropQueue, osDropPoint } from "./osDrop";

describe("перетаскивание из ОС", () => {
  it("сохраняет CSS-координаты на Retina macOS и пересчитывает физические пиксели Windows", () => {
    expect(osDropPoint(800, 400, 2, "MacIntel", "Macintosh")).toEqual({ x: 800, y: 400 });
    expect(osDropPoint(800, 400, 2, "Win32", "Windows NT")).toEqual({ x: 400, y: 200 });
    expect(osDropPoint(800, 400, 2, "", "Mozilla/5.0 (Macintosh; Intel Mac OS X)")).toEqual({ x: 800, y: 400 });
  });
  it("обрабатывает перетаскивания последовательно, даже если первый импорт медленный", async () => {
    const enqueue = createDropQueue();
    const order: string[] = [];
    let release!: () => void;
    const slow = new Promise<void>((resolve) => { release = resolve; });
    let done!: () => void;
    const finished = new Promise<void>((resolve) => { done = resolve; });
    enqueue(async () => { await slow; order.push("первый"); });
    enqueue(() => { order.push("второй"); done(); return Promise.resolve(); });
    await Promise.resolve();
    expect(order).toEqual([]);
    release(); await finished;
    expect(order).toEqual(["первый", "второй"]);
  });
});
