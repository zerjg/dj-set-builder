import { beforeEach, describe, expect, it, vi } from "vitest";
import { makeTrack } from "@/test/factories";
import { FLUSH_INTERVAL_MS, pruneLibraryTracks, useTracksStore } from "./tracks";

beforeEach(() => {
  useTracksStore.getState().flushTracks();
  useTracksStore.setState({ tracks: {} });
});

describe("tracks store", () => {
  it("upsert добавляет и обновляет поля", () => {
    const s = useTracksStore.getState();
    s.upsertTracks([makeTrack("a"), makeTrack("b")]);
    s.flushTracks();
    useTracksStore.getState().upsertTracks([makeTrack("a", { title: "T", duration: 5 })]);
    useTracksStore.getState().flushTracks();
    expect(useTracksStore.getState().getTrack("a")).toMatchObject({ title: "T", duration: 5 });
    expect(Object.keys(useTracksStore.getState().tracks)).toEqual(["a", "b"]);
    expect(useTracksStore.getState().getTrack("zzz")).toBeUndefined();
  });
});

describe("очередь и чистка реестра", () => {
  it("100 пачек по 200 → одна запись в стор; неизменённые записи сохраняют ссылку", () => {
    vi.useFakeTimers();
    try {
      useTracksStore.getState().upsertTracks([makeTrack("keep")]);
      useTracksStore.getState().flushTracks();
      const keep = useTracksStore.getState().tracks["keep"];
      let writes = 0;
      const un = useTracksStore.subscribe(() => writes++);
      for (let b = 0; b < 100; b++) {
        useTracksStore.getState().upsertTracks(Array.from({ length: 200 }, (_, i) => makeTrack(`t${b}-${i}`)));
      }
      useTracksStore.getState().upsertTracks([makeTrack("keep")]); // без изменений
      expect(writes).toBe(0);
      vi.advanceTimersByTime(FLUSH_INTERVAL_MS);
      expect(writes).toBe(1);
      expect(Object.keys(useTracksStore.getState().tracks)).toHaveLength(20001);
      expect(useTracksStore.getState().tracks["keep"]).toBe(keep);
      un();
    } finally {
      vi.useRealTimers();
    }
  });

  it("pruneLibraryTracks: удаляет только неупомянутые треки библиотеки без ссылок", () => {
    const reg = {
      a: makeTrack("a"),
      b: makeTrack("b"),
      c: makeTrack("c"),
      d: makeTrack("d", { source: "external" }),
    };
    const next = pruneLibraryTracks(reg, new Set(["a"]), (id) => id === "c");
    expect(Object.keys(next).sort()).toEqual(["a", "c", "d"]);
    expect(pruneLibraryTracks(next, new Set(["a"]), (id) => id === "c")).toBe(next);
  });
});
