import { DialogHost } from "@/components/Dialogs/DialogHost";
import { DragDrop } from "@/components/DragDrop/DragDrop";
import { useEffect } from "react";
import { LibraryPanel } from "@/components/LibraryPanel/LibraryPanel";
import { PlaylistPanel } from "@/components/PlaylistPanel/PlaylistPanel";
import { SetBoard } from "@/components/SetBoard/SetBoard";
import { Toaster } from "@/components/Toaster";
import { TopBar } from "@/components/TopBar";
import { installHotkeys } from "@/lib/hotkeys";
import { keepSubscribed } from "@/lib/subscriptions";
import * as peaksService from "@/lib/peaksService";
import { startHistory } from "@/store/history";
import { useLibraryStore } from "@/store/library";
import { usePlayerStore } from "@/store/player";

export default function App() {
  useEffect(() => {
    // Отказ подписки уже залогирован; подписки повторяются с паузой, а до того плеер и дорожки —
    // заглушки (§8.3).
    const stopLibrary = keepSubscribed(() => useLibraryStore.getState().init(), () => {
      const { root, tree, rescan } = useLibraryStore.getState();
      if (root !== null && tree === null) rescan().catch(() => undefined);
    });
    const stopPlayer = keepSubscribed(() => usePlayerStore.getState().init());
    const stopPeaks = keepSubscribed(() => {
      const peaks = peaksService.init();
      peaks.ready.catch((e: unknown) => console.error("Не удалось подписаться на пики", e));
      return peaks;
    });
    return () => {
      stopLibrary();
      stopPlayer();
      stopPeaks();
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
