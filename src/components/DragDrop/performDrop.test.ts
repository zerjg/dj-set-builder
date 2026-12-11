import { beforeEach, describe, expect, it, vi } from "vitest";
import { usePlaylistStore } from "@/store/playlist";
import { createDefaultSections, useSetStore } from "@/store/set";
import { performDrop } from "./performDrop";

function setEntries() {
  return useSetStore.getState().sections.flatMap((section) => section.entries.map((entry) => [section.id, entry.trackId]));
}

describe("перенос из сета в плейлист (PL-08)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    usePlaylistStore.setState({ entries: [], highlighted: null });
    useSetStore.setState({ sections: createDefaultSections() });
  });

  it("перемещает именно перетащенную запись в место отпускания", () => {
    usePlaylistStore.getState().add(["x", "y"]);
    useSetStore.getState().insertTracks("peak", ["а", "а"]);
    const entry = useSetStore.getState().sections.find((s) => s.id === "peak")?.entries[1];
    if (!entry) throw new Error("нет записи");

    performDrop({ kind: "set", ids: [entry.trackId], entryId: entry.entryId, label: "" }, { kind: "playlist", index: 1 });

    expect(usePlaylistStore.getState().entries.map((e) => e.trackId)).toEqual(["x", "а", "y"]);
    expect(useSetStore.getState().sections.find((s) => s.id === "peak")?.entries.map((e) => e.entryId)).not.toContain(entry.entryId);
    expect(setEntries()).toEqual([["peak", "а"]]);
  });

  it("если трек уже в плейлисте, запись уходит из сета, а строка подсвечивается", () => {
    usePlaylistStore.getState().add(["а"]);
    useSetStore.getState().insertTracks("welcome", ["а"]);
    const entry = useSetStore.getState().sections[0]?.entries[0];
    if (!entry) throw new Error("нет записи");

    performDrop({ kind: "set", ids: ["а"], entryId: entry.entryId, label: "" }, { kind: "playlist" });

    expect(usePlaylistStore.getState().entries.map((e) => e.trackId)).toEqual(["а"]);
    expect(usePlaylistStore.getState().highlighted).toBe("а");
    expect(setEntries()).toEqual([]);
  });
});
