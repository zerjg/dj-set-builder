import { expect, it } from "vitest";
import type { Track } from "@/ipc";
import { createDefaultSections } from "@/store/set";
import { missingTracks } from "./exportChecks";

const track = (path: string, status: Track["status"], title: string | null = null): Track => ({
  id: path, path, size: 1, mtime: 1, source: "library", title, artist: null,
  duration: null, bpm: null, key: null, status,
});

it("EXP-05: один пункт на трек со всеми секциями, без доступных треков", () => {
  const sections = createDefaultSections();
  sections[1]!.entries = [
    { entryId: "1", trackId: "/m/a.mp3" },
    { entryId: "2", trackId: "/m/b.mp3" },
    { entryId: "3", trackId: "/m/a.mp3" },
  ];
  sections[4]!.entries = [{ entryId: "4", trackId: "/m/a.mp3" }, { entryId: "5", trackId: "/m/нет.mp3" }];
  const registry = { "/m/a.mp3": track("/m/a.mp3", "missing", "Песня"), "/m/b.mp3": track("/m/b.mp3", "ok") };
  expect(missingTracks(sections, registry)).toEqual([
    { trackId: "/m/a.mp3", name: "Песня", sections: ["1 Opening", "4 Peak"] },
    { trackId: "/m/нет.mp3", name: "нет", sections: ["4 Peak"] },
  ]);
});
