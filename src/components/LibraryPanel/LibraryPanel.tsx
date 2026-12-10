import { CollapsiblePanel } from "@/components/CollapsiblePanel";
import { useUiStore } from "@/store/ui";

export function LibraryPanel() {
  const collapsed = useUiStore((s) => s.libraryPanelCollapsed);
  const toggle = useUiStore((s) => s.toggleLibraryPanel);
  return (
    <CollapsiblePanel title="Библиотека" side="right" collapsed={collapsed} onToggle={toggle}>
      <div className="flex justify-center p-4">
        {/* LIB-01 реализуется на этапе 2 */}
        <button
          type="button"
          disabled
          title="Этап 2"
          className="rounded border border-border bg-panel-2 px-3 py-1.5 text-sm text-muted opacity-60"
        >
          Выбрать папку с музыкой
        </button>
      </div>
    </CollapsiblePanel>
  );
}
