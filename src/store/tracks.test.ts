import { beforeEach, describe, expect, it } from "vitest";
import { makeTrack } from "@/test/factories";
import { useTracksStore } from "./tracks";

beforeEach(() => useTracksStore.setState({ tracks: {} }));

describe("tracks store", () => {
  it("upsert добавляет и обновляет поля", () => {
    const s = useTracksStore.getState();
    s.upsertTracks([makeTrack("a"), makeTrack("b")]);
    useTracksStore.getState().upsertTracks([makeTrack("a", { title: "T", duration: 5 })]);
    expect(useTracksStore.getState().getTrack("a")).toMatchObject({ title: "T", duration: 5 });
    expect(Object.keys(useTracksStore.getState().tracks)).toEqual(["a", "b"]);
    expect(useTracksStore.getState().getTrack("zzz")).toBeUndefined();
  });
});
