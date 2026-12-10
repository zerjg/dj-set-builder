import { describe, expect, it } from "vitest";
import { commands } from "@/ipc";

describe("ipc bindings", () => {
  it("экспортируют команду appInfo", () => {
    expect(typeof commands.appInfo).toBe("function");
  });
});
