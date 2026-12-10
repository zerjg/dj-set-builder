import type { Track, TrackId } from "@/types";

/** Имя файла без расширения; разделители `/` и `\`. Точка в начале имени расширением не считается. */
export function fileStem(path: string): string {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

/** TRK-01: «Название — Исполнитель»; только название → название; иначе имя файла без расширения. */
export function trackDisplayName(track: Pick<Track, "title" | "artist" | "path"> | undefined, id: TrackId): string {
  const title = track?.title?.trim();
  if (title) {
    const artist = track?.artist?.trim();
    return artist ? `${title} — ${artist}` : title;
  }
  return fileStem(track?.path ?? id);
}
