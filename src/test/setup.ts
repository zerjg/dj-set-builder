import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// globals: true включает авто-cleanup RTL, но явный вызов не зависит от настроек.
afterEach(() => {
  cleanup();
});

// jsdom не реализует canvas: отдаём заглушку контекста 2D (рисование в тестах не проверяется).
const noop = () => undefined;
const ctx2d = new Proxy({}, { get: () => noop, set: () => true });
HTMLCanvasElement.prototype.getContext = (() => ctx2d) as unknown as HTMLCanvasElement["getContext"];
