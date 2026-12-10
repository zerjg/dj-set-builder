import { WaveformWidthProvider } from "@/components/WaveformWidthProvider";
import { useSetStore } from "@/store/set";
import { useTracksStore } from "@/store/tracks";
import { SectionView } from "./SectionView";

export function SetBoard() {
  const sections = useSetStore((s) => s.sections);
  const toggle = useSetStore((s) => s.toggleSectionCollapsed);
  const tracks = useTracksStore((s) => s.tracks);
  return <main className="h-full min-w-0 max-w-[780px] flex-1 overflow-y-auto bg-bg"><WaveformWidthProvider><div className="flex flex-col gap-3 p-4">
    {sections.map((section, i) => <SectionView key={section.id} section={section} index={i} tracks={tracks} onToggle={() => toggle(section.id)} />)}
  </div></WaveformWidthProvider></main>;
}
