import type { Track } from "@/types";

export const makeTrack = (id: string, over: Partial<Track> = {}): Track => ({
  id,
  path: id,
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
