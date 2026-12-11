import { beforeEach, describe, expect, it } from "vitest";
import { usePlaylistStore } from "./playlist";
import { createDefaultSections, useSetStore } from "./set";

describe("записи плейлиста и сета", () => {
  beforeEach(() => { usePlaylistStore.setState({ entries: [], highlighted: null }); useSetStore.setState({ sections: createDefaultSections() }); });
  it("не добавляет повторы и сохраняет порядок при переносе", () => {
    const store = usePlaylistStore.getState(); store.add(["а", "б", "а"]);
    expect(usePlaylistStore.getState().entries.map((e) => e.trackId)).toEqual(["а", "б"]);
    expect(usePlaylistStore.getState().highlighted).toBe("а");
    const first = usePlaylistStore.getState().entries[0];
    if (!first) throw new Error("нет записи");
    store.move(first.entryId, 2);
    expect(usePlaylistStore.getState().entries.map((e) => e.trackId)).toEqual(["б", "а"]);
  });
  it("разрешает повторы и переносит именно выбранную запись между секциями", () => {
    const store = useSetStore.getState(); store.insertTracks("opening", ["а", "а"]);
    const entries = useSetStore.getState().sections[0]?.entries ?? [];
    expect(entries).toHaveLength(2); expect(entries[0]?.entryId).not.toBe(entries[1]?.entryId);
    const entry = entries[0]; if (!entry) throw new Error("нет записи");
    store.moveEntry(entry.entryId, "buildUp");
    expect(useSetStore.getState().sections[0]?.entries).toHaveLength(1);
    expect(useSetStore.getState().sections[2]?.entries[0]?.entryId).toBe(entry.entryId);
  });
});
