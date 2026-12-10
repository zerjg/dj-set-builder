import { CollapsiblePanel } from "@/components/CollapsiblePanel";
import { useUiStore } from "@/store/ui";

export function PlaylistPanel() {
  const collapsed = useUiStore((s) => s.playlistPanelCollapsed);
  const toggle = useUiStore((s) => s.togglePlaylistPanel);
  return (
    <CollapsiblePanel title="Кастомный плейлист" side="left" collapsed={collapsed} onToggle={toggle}>
      <p className="p-4 text-xs text-muted">Перетащите сюда треки из библиотеки или файлы из Finder/Explorer</p>
    </CollapsiblePanel>
  );
}
