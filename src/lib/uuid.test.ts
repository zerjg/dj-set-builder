import { describe, expect, it, vi } from "vitest";
import { uuidV4 } from "./uuid";
import { usePlaylistStore } from "@/store/playlist";
import { createDefaultSections, useSetStore } from "@/store/set";

describe("UUID v4", () => {
  it("создаёт записи без crypto.randomUUID", () => {
    const randomUUID = vi.spyOn(crypto, "randomUUID").mockImplementation(() => { throw new Error("randomUUID недоступен"); });
    try {
      usePlaylistStore.setState({ entries: [], highlighted: null });
      useSetStore.setState({ sections: createDefaultSections() });
      usePlaylistStore.getState().add(["трек"]);
      useSetStore.getState().insertTracks("welcome", ["трек"]);
      const ids = [uuidV4(), usePlaylistStore.getState().entries[0]?.entryId, useSetStore.getState().sections[0]?.entries[0]?.entryId];
      expect(new Set(ids).size).toBe(3);
      for (const id of ids) expect(id).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
      expect(randomUUID).not.toHaveBeenCalled();
    } finally { randomUUID.mockRestore(); }
  });
});
