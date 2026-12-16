import { beforeEach, describe, expect, it, vi } from "vitest";
import { commands } from "@/ipc";
import { fileNameKey, findCandidates, relinkTrack, replaceTrackInEntries } from "@/lib/relink";
import { usePlaylistStore } from "@/store/playlist";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useTracksStore } from "@/store/tracks";
import { makeTrack } from "@/test/factories";

vi.mock("@/ipc", () => ({ commands: { expandPaths: vi.fn() }, events: {} }));

beforeEach(() => {
  usePlaylistStore.setState({ entries: [], highlighted: null });
  useSetStore.setState({ sections: createDefaultSections() });
  useTracksStore.setState({ tracks: {} });
});

describe("перепривязка пропавших файлов (SES-08)", () => {
  it("имя файла сравнивается без папок, регистра и формы Unicode", () => {
    expect(fileNameKey("/a/b/Йога.MP3")).toBe(fileNameKey("C:\\Музыка\\йога.mp3".normalize("NFD")));
  });

  it("кандидаты: сначала совпадение имени и размера, иначе имя с другим размером", () => {
    const missing = makeTrack("/old/Трек.mp3", { size: 100, status: "missing" });
    const registry = {
      [missing.id]: missing,
      "/lib/a/Трек.mp3": makeTrack("/lib/a/Трек.mp3", { size: 100 }),
      "/lib/b/трек.mp3": makeTrack("/lib/b/трек.mp3", { size: 200 }),
      "/ext/Трек.mp3": makeTrack("/ext/Трек.mp3", { size: 100, source: "external" }),
      "/lib/c/Другой.mp3": makeTrack("/lib/c/Другой.mp3", { size: 100 }),
    };
    expect(findCandidates(missing, missing.id, registry)).toEqual([{ path: "/lib/a/Трек.mp3", sameSize: true }]);
    delete (registry as Record<string, unknown>)["/lib/a/Трек.mp3"];
    expect(findCandidates(missing, missing.id, registry)).toEqual([{ path: "/lib/b/трек.mp3", sameSize: false }]);
  });

  it("замена во всех записях; повтор в плейлисте убирается", () => {
    usePlaylistStore.getState().add(["/new.mp3", "/old.mp3", "/x.mp3"]);
    useSetStore.getState().insertTracks("peak", ["/old.mp3", "/old.mp3"]);
    replaceTrackInEntries("/old.mp3", "/new.mp3");
    expect(usePlaylistStore.getState().entries.map((e) => e.trackId)).toEqual(["/new.mp3", "/x.mp3"]);
    expect(useSetStore.getState().sections[4]?.entries.map((e) => e.trackId)).toEqual(["/new.mp3", "/new.mp3"]);
  });

  it("relinkTrack читает файл и меняет путь, трек получает статус ok", async () => {
    useTracksStore.setState({ tracks: { "/old.mp3": makeTrack("/old.mp3", { status: "missing" }) } });
    useSetStore.getState().insertTracks("opening", ["/old.mp3"]);
    vi.mocked(commands.expandPaths).mockResolvedValue({ tracks: [makeTrack("/new.mp3", { source: "external", title: "Новый" })], skipped: 0 });
    await expect(relinkTrack("/old.mp3", "/new.mp3")).resolves.toBe(true);
    expect(useSetStore.getState().sections[1]?.entries[0]?.trackId).toBe("/new.mp3");
    expect(useTracksStore.getState().tracks["/new.mp3"]?.status).toBe("ok");
    vi.mocked(commands.expandPaths).mockResolvedValue({ tracks: [], skipped: 1 });
    await expect(relinkTrack("/new.mp3", "/x.txt")).resolves.toBe(false);
  });
});
