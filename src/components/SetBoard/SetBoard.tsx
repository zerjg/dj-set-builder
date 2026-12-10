import { useSetStore } from "@/store/set";
import type { Track, TrackId } from "@/types";
import { SectionView } from "./SectionView";

// TODO этап 2: треки из library store
const NO_TRACKS: Record<TrackId, Track> = {};

export function SetBoard() {
  const sections = useSetStore((s) => s.sections);
  const toggle = useSetStore((s) => s.toggleSectionCollapsed);
  return (
    <main className="h-full min-w-0 flex-1 overflow-y-auto bg-bg">
      <div className="flex flex-col gap-3 p-4">
        {sections.map((section, i) => (
          <SectionView key={section.id} section={section} index={i} tracks={NO_TRACKS} onToggle={() => toggle(section.id)} />
        ))}
      </div>
    </main>
  );
}
