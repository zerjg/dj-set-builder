import { commands, events, type MenuAction, type Session, type SessionLoad } from "@/ipc";
import { confirm } from "@/store/dialogs";
import { errorMessage } from "@/lib/errors";
import { clearHistory } from "@/store/history";
import { useSelectionStore } from "@/store/selection";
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

function notify(notice: string | null, readOnly: boolean) {
  if (notice !== null) pushToast({ message: notice, kind: readOnly ? "error" : "info", timeoutMs: 0 });
}

/** Состояние сета, плейлиста, панелей и настроек из сессии (общая часть запуска и импорта). */
function applyDocument(session: Session) {
  useSetStore.setState({ setName: session.setName, sections: session.sections });
  usePlaylistStore.setState({ entries: session.customPlaylist });
  useUiStore.setState({
    libraryPanelCollapsed: session.ui.libraryPanelCollapsed,
    playlistPanelCollapsed: session.ui.playlistPanelCollapsed,
    libraryPanelWidth: panelWidth(session.ui.libraryPanelWidth),
    playlistPanelWidth: panelWidth(session.ui.playlistPanelWidth),
  });
  useSettingsStore.setState({ exportStructure: session.settings.exportStructure });
  if (session.settings.volume !== null) usePlayerStore.getState().setVolume(session.settings.volume);
  const device = session.settings.audioDevice ?? null;
  if (device !== useSettingsStore.getState().audioDevice) {
    void useSettingsStore.getState().selectAudioDevice(device);
  }
  useSelectionStore.getState().clear();
  // DEL-03: история не сохраняется между запусками; загруженная сессия — исходное состояние.
  clearHistory();
}

function restore({ session, notice, readOnly }: SessionLoad) {
  notify(notice, readOnly);
  if (session === null) return;
  useTracksStore.setState({ tracks: session.tracks });
  useLibraryStore.setState({
    root: session.libraryRoot,
    expandedFolders: session.ui.expandedFolders,
  });
  applyDocument(session);
}

const state = {
  initialized: false,
  createdAt: new Date().toISOString(),
  writable: false,
  closing: false,
  /** Идёт импорт (SES-07): автосохранение ждёт. */
  busy: false,
  timer: undefined as ReturnType<typeof setTimeout> | undefined,
  saveInProgress: Promise.resolve(),
};

function report(error: unknown, fallback: string) {
  pushToast({ message: errorMessage(error, fallback), kind: "error", timeoutMs: 0 });
}

function queueSave() {
  if (!state.writable || state.closing || state.busy) return;
  clearTimeout(state.timer);
  state.timer = setTimeout(() => {
    state.saveInProgress = state.saveInProgress.then(async () => {
      if (state.closing) return;
      try {
        await commands.sessionSave(snapshot(state.createdAt));
      } catch (error) {
        report(error, "Не удалось сохранить сессию");
      }
    });
  }, SAVE_DELAY_MS);
}

/** Записать отложенное автосохранение сейчас и дождаться всех записей. */
async function flushSave(): Promise<void> {
  if (state.timer !== undefined) {
    clearTimeout(state.timer);
    state.timer = undefined;
    if (state.writable && !state.closing) {
      state.saveInProgress = state.saveInProgress.then(() => commands.sessionSave(snapshot(state.createdAt))).then(() => undefined);
    }
  }
  await state.saveInProgress;
}

async function close(discard = false) {
  if (state.closing) return;
  state.closing = true;
  clearTimeout(state.timer);
  try {
    await state.saveInProgress;
    await commands.sessionClose(state.writable && !discard ? snapshot(state.createdAt) : null);
  } catch (error) {
    state.closing = false;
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

/** SES-07: «Сохранить копию сессии…». */
export async function saveSessionCopy(): Promise<void> {
  try {
    const path = await commands.sessionSaveCopy(snapshot(state.createdAt));
    if (path !== null) pushToast({ message: `Копия сессии сохранена: ${path}` });
  } catch (error) {
    report(error, "Не удалось сохранить копию сессии");
  }
}

/** SES-07, CFG-04: «Показать файл сессии». */
export async function revealSessionFile(): Promise<void> {
  try {
    await commands.sessionReveal();
  } catch (error) {
    report(error, "Не удалось показать файл сессии");
  }
}

/**
 * SES-07: «Загрузить сессию из файла…». После подтверждения текущее состояние записывается,
 * Rust копирует его в `session.bak.json` и делает выбранный файл рабочей сессией.
 * Пустой корень библиотеки в файле оставляет текущую библиотеку.
 */
export async function importSession(): Promise<void> {
  if (state.busy || state.closing) return;
  const ok = await confirm({
    title: "Загрузить сессию из файла?",
    message: "Текущие сет, плейлист и настройки будут заменены. Текущая сессия сохранится в резервную копию session.bak.json.",
    confirmLabel: "Выбрать файл…",
  });
  if (!ok) return;
  state.busy = true;
  try {
    try {
      await flushSave();
    } catch (error) {
      report(error, "Не удалось сохранить текущую сессию перед загрузкой");
      return;
    }
    let loaded: SessionLoad | null;
    try {
      loaded = await commands.sessionImport();
    } catch (error) {
      report(error, "Не удалось загрузить сессию");
      return;
    }
    if (loaded?.session == null) return;
    const session = loaded.session;
    notify(loaded.notice, false);
    useTracksStore.getState().flushTracks();
    useTracksStore.setState((s) => ({ tracks: { ...s.tracks, ...session.tracks } }));
    applyDocument(session);
    state.createdAt = session.createdAt;
    state.writable = true;
    if (session.libraryRoot !== null) {
      void useLibraryStore.getState().openRoot(session.libraryRoot, session.ui.expandedFolders);
    }
    pushToast({ message: "Сессия загружена из файла" });
  } finally {
    state.busy = false;
  }
  queueSave();
}

/** SES-08: проверить существование файлов треков плейлиста и сета (внешние файлы не отслеживаются `notify`). */
let checking = false;
export async function refreshTrackStatuses(): Promise<void> {
  if (checking) return;
  const ids = [...referencedIds()];
  if (ids.length === 0) return;
  checking = true;
  try {
    const statuses = await commands.checkTracks(ids);
    const { tracks, upsertTracks } = useTracksStore.getState();
    upsertTracks(ids.flatMap((id, i) => {
      const track = tracks[id];
      const status = statuses[i];
      return track && status && track.status !== status ? [{ ...track, status }] : [];
    }));
  } catch (error) {
    console.error("check_tracks", error);
  } finally {
    checking = false;
  }
}

function runMenuAction(action: MenuAction) {
  if (action === "saveCopy") void saveSessionCopy();
  else if (action === "import") void importSession();
  else void revealSessionFile();
}

export async function initializeSession(): Promise<void> {
  if (state.initialized) return;
  state.initialized = true;

  try {
    await events.sessionCloseRequested.listen(() => void close());
  } catch (error) {
    report(error, "Не удалось подключить сохранение при закрытии");
    return;
  }

  try {
    const loaded = await commands.sessionLoad();
    restore(loaded);
    state.createdAt = loaded.session?.createdAt ?? state.createdAt;
    state.writable = !loaded.readOnly;
  } catch (error) {
    report(error, "Не удалось восстановить сессию");
    return;
  }

  events.menuAction.listen((e) => runMenuAction(e.payload.action)).catch((error: unknown) => console.error("menu:action", error));
  window.addEventListener("focus", () => void refreshTrackStatuses());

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

/** Только для тестов: сбросить состояние модуля. */
export function resetSessionForTests(): void {
  clearTimeout(state.timer);
  Object.assign(state, { initialized: false, createdAt: new Date().toISOString(), writable: false, closing: false, busy: false, timer: undefined, saveInProgress: Promise.resolve() });
}
