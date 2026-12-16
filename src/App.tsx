import { DialogHost } from "@/components/Dialogs/DialogHost";
import { DragDrop } from "@/components/DragDrop/DragDrop";
import { useEffect } from "react";
import { LibraryPanel } from "@/components/LibraryPanel/LibraryPanel";
import { PlaylistPanel } from "@/components/PlaylistPanel/PlaylistPanel";
import { SetBoard } from "@/components/SetBoard/SetBoard";
import { Toaster } from "@/components/Toaster";
import { TopBar } from "@/components/TopBar";
import { installHotkeys } from "@/lib/hotkeys";
import * as peaksService from "@/lib/peaksService";
import { startHistory } from "@/store/history";
import { useLibraryStore } from "@/store/library";
import { usePlayerStore } from "@/store/player";

export default function App() {
  useEffect(() => {
    const { ready, dispose } = useLibraryStore.getState().init();
    let active = true;
    ready.then(() => {
      if (!active) return;
      const { root, tree, rescan } = useLibraryStore.getState();
      if (root !== null && tree === null) return rescan();
    }).catch(() => undefined);
    return () => {
      active = false;
      dispose();
    };
  }, []);
  useEffect(() => {
    const player = usePlayerStore.getState().init();
    const peaks = peaksService.init();
    // Отказ подписки уже залогирован; плеер и дорожки остаются заглушками.
    player.ready.catch(() => undefined);
    peaks.ready.catch((e: unknown) => console.error("Не удалось подписаться на пики", e));
    return () => {
      player.dispose();
      peaks.dispose();
    };
  }, []);
  useEffect(() => {
    const stopHistory = startHistory();
    const removeHotkeys = installHotkeys();
    return () => {
      stopHistory();
      removeHotkeys();
    };
  }, []);
  return (
    <DragDrop><div className="flex h-full flex-col overflow-hidden bg-bg text-text">
      <TopBar />
      <div className="flex min-h-0 flex-1">
        <div className="flex min-w-[320px] flex-1 justify-center">
          <SetBoard />
        </div>
        <PlaylistPanel />
        <LibraryPanel />
      </div>
      <Toaster />
      <DialogHost />
    </div></DragDrop>
  );
}
