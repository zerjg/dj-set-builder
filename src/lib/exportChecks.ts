import { trackDisplayName } from "@/lib/trackDisplay";
import type { Section, Track, TrackId } from "@/types";

export interface MissingTrack {
  trackId: TrackId;
  name: string;
  /** Секции, где встречается трек, в виде «1 Opening». */
  sections: string[];
}

/** EXP-05: треки сета «Файл не найден» (или без записи в реестре), по одному на трек, в порядке сета. */
export function missingTracks(sections: Section[], registry: Record<TrackId, Track>): MissingTrack[] {
  const found = new Map<TrackId, MissingTrack>();
  sections.forEach((section, index) => {
    const label = `${index} ${section.name}`;
    for (const { trackId } of section.entries) {
      const track = registry[trackId];
      if (track?.status === "ok") continue;
      const item = found.get(trackId) ?? { trackId, name: trackDisplayName(track, trackId), sections: [] };
      if (!item.sections.includes(label)) item.sections.push(label);
      found.set(trackId, item);
    }
  });
  return [...found.values()];
}
