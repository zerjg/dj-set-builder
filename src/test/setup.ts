import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// globals: true включает авто-cleanup RTL, но явный вызов не зависит от настроек.
afterEach(() => {
  cleanup();
});
