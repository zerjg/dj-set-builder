import { useEffect } from "react";
import { LibraryPanel } from "@/components/LibraryPanel/LibraryPanel";
import { PlaylistPanel } from "@/components/PlaylistPanel/PlaylistPanel";
import { SetBoard } from "@/components/SetBoard/SetBoard";
import { TopBar } from "@/components/TopBar";
import { useLibraryStore } from "@/store/library";

export default function App() {
  useEffect(() => useLibraryStore.getState().init(), []);
  return (
    <div className="flex h-full flex-col overflow-hidden bg-bg text-text">
      <TopBar />
      <div className="flex min-h-0 flex-1">
        <PlaylistPanel />
        <SetBoard />
        <LibraryPanel />
      </div>
    </div>
  );
}
