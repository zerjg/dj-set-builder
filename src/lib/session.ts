import { commands, events, type Session, type SessionLoad } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { clearHistory } from "@/store/history";
import { useLibraryStore } from "@/store/library";
import { usePlayerStore } from "@/store/player";
import { usePlaylistStore } from "@/store/playlist";
import { useSetStore } from "@/store/set";
import { useSettingsStore } from "@/store/settings";
import { pushToast } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import { panelWidth, useUiStore } from "@/store/ui";

const SAVE_DELAY_MS = 1000;

function referencedIds() {
  const playlist = usePlaylistStore.getState().entries;
  const sections = useSetStore.getState().sections;
  return new Set([...playlist, ...sections.flatMap((section) => section.entries)].map((entry) => entry.trackId));
}

function snapshot(createdAt: string): Session {
  useTracksStore.getState().flushTracks();
  const { root, expandedFolders } = useLibraryStore.getState();
  const { libraryPanelCollapsed, playlistPanelCollapsed, libraryPanelWidth, playlistPanelWidth } = useUiStore.getState();
  const { setName, sections } = useSetStore.getState();
  const { audioDevice, exportStructure } = useSettingsStore.getState();
  const { tracks } = useTracksStore.getState();
  const referenced = [...referencedIds()].flatMap((id) => {
    const track = tracks[id];
    return track === undefined ? [] : [[id, track] as const];
  });
  return {
    version: 3,
    createdAt,
    setName,
    libraryRoot: root,
    tracks: Object.fromEntries(referenced),
    customPlaylist: usePlaylistStore.getState().entries,
    sections,
    ui: { libraryPanelCollapsed, playlistPanelCollapsed, libraryPanelWidth, playlistPanelWidth, expandedFolders },
    settings: { volume: usePlayerStore.getState().volume, audioDevice, exportStructure },
  };
}

function restore({ session, notice, readOnly }: SessionLoad) {
  if (notice !== null) pushToast({ message: notice, kind: readOnly ? "error" : "info", timeoutMs: 0 });
  if (session === null) return;

  useTracksStore.setState({ tracks: session.tracks });
  useSetStore.setState({ setName: session.setName, sections: session.sections });
  usePlaylistStore.setState({ entries: session.customPlaylist });
  useUiStore.setState({
    libraryPanelCollapsed: session.ui.libraryPanelCollapsed,
    playlistPanelCollapsed: session.ui.playlistPanelCollapsed,
    libraryPanelWidth: panelWidth(session.ui.libraryPanelWidth),
    playlistPanelWidth: panelWidth(session.ui.playlistPanelWidth),
  });
  useLibraryStore.setState({
    root: session.libraryRoot,
    expandedFolders: session.ui.expandedFolders,
  });
  useSettingsStore.setState({ exportStructure: session.settings.exportStructure });
  if (session.settings.volume !== null) usePlayerStore.getState().setVolume(session.settings.volume);
  if (session.settings.audioDevice !== null) {
    void useSettingsStore.getState().selectAudioDevice(session.settings.audioDevice);
  }
  // DEL-03: история не сохраняется между запусками; загруженная сессия — исходное состояние.
  clearHistory();
}

export async function initializeSession(): Promise<void> {
  let createdAt = new Date().toISOString();
  let writable = false;
  let closing = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let saveInProgress = Promise.resolve();

  function report(error: unknown, fallback: string) {
    pushToast({ message: errorMessage(error, fallback), kind: "error", timeoutMs: 0 });
  }

  function queueSave() {
    if (!writable || closing) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      saveInProgress = saveInProgress.then(async () => {
        if (closing) return;
        try {
          await commands.sessionSave(snapshot(createdAt));
        } catch (error) {
          report(error, "Не удалось сохранить сессию");
        }
      });
    }, SAVE_DELAY_MS);
  }

  async function close(discard = false) {
    if (closing) return;
    closing = true;
    clearTimeout(timer);
    try {
      await saveInProgress;
      await commands.sessionClose(writable && !discard ? snapshot(createdAt) : null);
    } catch (error) {
      closing = false;
      if (discard) {
        report(error, "Не удалось закрыть приложение");
        return;
      }
      pushToast({
        message: `Не удалось сохранить сессию при закрытии. ${errorMessage(error, "Запись не завершена.")}`,
        kind: "error",
        timeoutMs: 0,
        action: { label: "Закрыть без сохранения", onClick: () => void close(true) },
      });
    }
  }

  try {
    await events.sessionCloseRequested.listen(() => void close());
  } catch (error) {
    report(error, "Не удалось подключить сохранение при закрытии");
    return;
  }

  try {
    const loaded = await commands.sessionLoad();
    restore(loaded);
    createdAt = loaded.session?.createdAt ?? createdAt;
    writable = !loaded.readOnly;
  } catch (error) {
    report(error, "Не удалось восстановить сессию");
    return;
  }

  useSetStore.subscribe((next, prev) => {
    if (next.setName !== prev.setName || next.sections !== prev.sections) queueSave();
  });
  usePlaylistStore.subscribe((next, prev) => {
    if (next.entries !== prev.entries) queueSave();
  });
  useLibraryStore.subscribe((next, prev) => {
    if (next.root !== prev.root || next.expandedFolders !== prev.expandedFolders) queueSave();
  });
  useUiStore.subscribe(queueSave);
  useSettingsStore.subscribe((next, prev) => {
    if (next.audioDevice !== prev.audioDevice || next.exportStructure !== prev.exportStructure) queueSave();
  });
  usePlayerStore.subscribe((next, prev) => {
    if (next.volume !== prev.volume) queueSave();
  });
  useTracksStore.subscribe((next, prev) => {
    if (next.tracks === prev.tracks) return;
    for (const id of referencedIds()) {
      if (next.tracks[id] !== prev.tracks[id]) {
        queueSave();
        return;
      }
    }
  });
}
