import { describe, expect, it } from "vitest";
import { formatDuration, pluralRu } from "./format";
import { entriesDuration, setTotalDuration } from "./duration";
import { defaultSetName, normalizeSetName } from "./setName";
import type { Section, Track } from "@/types";

const forms = ["трек", "трека", "треков"] as const;

describe("formatDuration", () => {
  it("форматирует", () => {
    expect(formatDuration(0)).toBe("0:00");
    expect(formatDuration(65)).toBe("1:05");
    expect(formatDuration(3600)).toBe("1:00:00");
    expect(formatDuration(7875)).toBe("2:11:15");
  });
  it("округляет вниз и защищается от мусора", () => {
    expect(formatDuration(59.9)).toBe("0:59");
    expect(formatDuration(3599.99)).toBe("59:59");
    expect(formatDuration(-5)).toBe("0:00");
    expect(formatDuration(NaN)).toBe("0:00");
  });
});

describe("pluralRu", () => {
  it.each([
    [0, "треков"],
    [1, "трек"],
    [2, "трека"],
    [5, "треков"],
    [11, "треков"],
    [12, "треков"],
    [21, "трек"],
    [22, "трека"],
    [25, "треков"],
    [111, "треков"],
    [101, "трек"],
  ])("%i -> %s", (n, word) => {
    expect(pluralRu(n, forms)).toBe(word);
  });
});

const track = (id: string, duration: number | null = null): Track => ({
  id,
  title: null,
  artist: null,
  bpm: null,
  key: null,
  path: id,
  size: 0,
  mtime: 0,
  source: "library",
  status: "ok",
  duration,
});

const section = (trackIds: string[]): Section => ({
  id: "flowing",
  name: "F",
  color: "#000000",
  collapsed: false,
  entries: trackIds.map((trackId, i) => ({ entryId: `e${i}`, trackId })),
});

describe("setTotalDuration", () => {
  it("пустой сет = 0", () => {
    expect(setTotalDuration([section([])], {})).toBe(0);
  });
  it("суммирует, повторы считаются, undefined = 0, неизвестный трек = 0", () => {
    const tracks = { a: track("a", 100), b: track("b"), c: track("c", 20.5) };
    expect(entriesDuration(section(["a", "a", "b", "zzz"]).entries, tracks)).toBe(200);
    expect(setTotalDuration([section(["a", "c"]), section(["a", "b"])], tracks)).toBe(220.5);
  });
  it("округляется только итог при отображении, не слагаемые", () => {
    const tracks = { a: track("a", 30.6), b: track("b", 30.6) };
    const secs = [section(["a"]), section(["b"])];
    // по секциям: floor(30.6)+floor(30.6) = 60, но Σ = 61.2 -> 1:01
    expect(formatDuration(entriesDuration(secs[0]!.entries, tracks))).toBe("0:30");
    expect(formatDuration(setTotalDuration(secs, tracks))).toBe("1:01");
  });
});

describe("setName", () => {
  it("defaultSetName", () => {
    expect(defaultSetName(new Date(2026, 11, 10))).toBe("Ecstatic Dance 2026-12-10");
    expect(defaultSetName(new Date(2026, 0, 5))).toBe("Ecstatic Dance 2026-01-05");
  });
  it("normalizeSetName", () => {
    expect(normalizeSetName("  Hi  ")).toBe("Hi");
    expect(normalizeSetName("   ")).toBeNull();
  });
});
