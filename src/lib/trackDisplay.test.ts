import { describe, expect, it } from "vitest";
import type { Track } from "@/types";
import { trackDisplayName } from "./trackDisplay";

const mk = (over: Partial<Track>): Track => ({
  id: "/m/a.mp3",
  path: "/m/a.mp3",
  size: 1,
  mtime: 1,
  source: "library",
  title: null,
  artist: null,
  duration: null,
  bpm: null,
  key: null,
  status: "ok",
  ...over,
});

describe("trackDisplayName", () => {
  it("название и исполнитель", () => {
    expect(trackDisplayName(mk({ title: "Песня", artist: "Артист" }), "x")).toBe("Песня — Артист");
  });
  it("только название", () => {
    expect(trackDisplayName(mk({ title: "Песня" }), "x")).toBe("Песня");
    expect(trackDisplayName(mk({ title: "Песня", artist: "  " }), "x")).toBe("Песня");
  });
  it("без тегов — имя файла без расширения", () => {
    expect(trackDisplayName(mk({}), "x")).toBe("a");
    expect(trackDisplayName(mk({ artist: "Только артист" }), "x")).toBe("a");
  });
  it("Windows-путь с кириллицей", () => {
    const path = "C:\\Music\\Трек 1.flac";
    expect(trackDisplayName(mk({ path }), path)).toBe("Трек 1");
  });
  it("несколько точек", () => {
    expect(trackDisplayName(undefined, "/m/Mix v1.2.final.mp3")).toBe("Mix v1.2.final");
  });
  it("трека нет в реестре — по id", () => {
    expect(trackDisplayName(undefined, "/m/sub/Песня.ogg")).toBe("Песня");
  });
});
