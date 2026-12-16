import { afterEach, describe, expect, it, vi } from "vitest";
import { commands, events, type SessionLoad } from "@/ipc";
import { importSession, initializeSession, refreshTrackStatuses, resetSessionForTests } from "@/lib/session";
import { useDialogsStore } from "@/store/dialogs";
import { lastStepId, startHistory } from "@/store/history";
import { usePlaylistStore } from "@/store/playlist";
import { createDefaultSections, useSetStore } from "@/store/set";
import { useTracksStore } from "@/store/tracks";
import { useToastsStore } from "@/store/toasts";
import { useUiStore } from "@/store/ui";
import { makeTrack } from "@/test/factories";

vi.mock("@/ipc", () => ({
  commands: {
    sessionLoad: vi.fn(),
    sessionSave: vi.fn(),
    sessionClose: vi.fn(),
    sessionImport: vi.fn(),
    sessionSaveCopy: vi.fn(),
    checkTracks: vi.fn(),
    scanLibrary: vi.fn(() => new Promise(() => undefined)),
  },
  events: { sessionCloseRequested: { listen: vi.fn() }, menuAction: { listen: vi.fn(() => Promise.resolve(() => undefined)) } },
}));

afterEach(() => {
  vi.useRealTimers();
  resetSessionForTests();
});

function sampleSession(trackId: string, setName: string): NonNullable<SessionLoad["session"]> {
  return {
    version: 3,
    createdAt: "2026-12-10T18:00:00Z",
    setName,
    libraryRoot: null,
    tracks: { [trackId]: makeTrack(trackId) },
    customPlaylist: [{ entryId: `e-${setName}`, trackId }],
    sections: createDefaultSections(),
    ui: { libraryPanelCollapsed: false, playlistPanelCollapsed: false, libraryPanelWidth: null, playlistPanelWidth: null, expandedFolders: [] },
    settings: { volume: null, audioDevice: null, exportStructure: "sections" },
  };
}

describe("сохранение сессии", () => {
  it("закрытие ждёт текущего автосохранения и передаёт свежий снимок со ссылочными треками", async () => {
    vi.useFakeTimers();
    const trackId = "/Музыка/трек.mp3";
    const session: NonNullable<SessionLoad["session"]> = {
      version: 3,
      createdAt: "2026-12-10T18:00:00Z",
      setName: "Сет",
      libraryRoot: null,
      tracks: { [trackId]: makeTrack(trackId) },
      customPlaylist: [{ entryId: "candidate", trackId }],
      sections: createDefaultSections(),
      ui: { libraryPanelCollapsed: false, playlistPanelCollapsed: false, libraryPanelWidth: 410, playlistPanelWidth: null, expandedFolders: [] },
      settings: { volume: null, audioDevice: null, exportStructure: "both" },
    };
    vi.mocked(commands.sessionLoad).mockResolvedValue({
      session,
      notice: null,
      readOnly: false,
    });
    let finishWrite: () => void = () => undefined;
    vi.mocked(commands.sessionSave).mockReturnValue(new Promise((resolve) => {
      finishWrite = () => resolve(null);
    }));
    vi.mocked(commands.sessionClose)
      .mockRejectedValueOnce(new Error("Диск недоступен"))
      .mockResolvedValue(null);
    vi.mocked(events.sessionCloseRequested.listen).mockResolvedValue(() => undefined);

    await initializeSession();
    expect(useUiStore.getState()).toMatchObject({ libraryPanelWidth: 410, playlistPanelWidth: 320 });
    const listener = vi.mocked(events.sessionCloseRequested.listen).mock.calls[0]?.[0];
    expect(listener).toBeDefined();
    expect(useSetStore.getState().setName).toBe("Сет");
    useTracksStore.getState().upsertTracks([makeTrack("/Музыка/лишний.mp3")]);
    useSetStore.getState().setSetName("Первое название");
    await vi.advanceTimersByTimeAsync(999);
    expect(commands.sessionSave).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(commands.sessionSave).toHaveBeenCalledWith(
      expect.objectContaining({ setName: "Первое название", tracks: session.tracks }),
    );

    useSetStore.getState().setSetName("Итоговое название");
    useUiStore.getState().setPlaylistPanelWidth(460);
    listener?.({ event: "session:close-requested", id: 1, payload: null });
    expect(commands.sessionClose).not.toHaveBeenCalled();
    finishWrite();
    await vi.advanceTimersByTimeAsync(1000);
    expect(commands.sessionSave).toHaveBeenCalledTimes(1);
    expect(commands.sessionClose).toHaveBeenCalledWith(
      expect.objectContaining({
        createdAt: session.createdAt,
        setName: "Итоговое название",
        tracks: session.tracks,
      }),
    );
    expect(vi.mocked(commands.sessionClose).mock.calls[0]?.[0]?.ui).toMatchObject({
      libraryPanelWidth: 410,
      playlistPanelWidth: 460,
    });
    const action = useToastsStore.getState().toasts.find((toast) => toast.message.includes("Диск недоступен"))?.action;
    expect(action?.label).toBe("Закрыть без сохранения");
    action?.onClick();
    await vi.advanceTimersByTimeAsync(0);
    expect(commands.sessionClose).toHaveBeenLastCalledWith(null);
  });

  it("SES-07: импорт после подтверждения записывает текущее, заменяет сет и плейлист и очищает историю", async () => {
    vi.mocked(events.sessionCloseRequested.listen).mockResolvedValue(() => undefined);
    vi.mocked(commands.sessionLoad).mockResolvedValue({ session: sampleSession("/a.mp3", "Старый"), notice: null, readOnly: false });
    vi.mocked(commands.sessionSave).mockResolvedValue(null);
    vi.mocked(commands.sessionImport).mockResolvedValue({ session: sampleSession("/b.mp3", "Из файла"), notice: null, readOnly: false });
    await initializeSession();
    const stop = startHistory();
    useSetStore.getState().setSetName("Несохранённое");
    await Promise.resolve();
    expect(lastStepId()).not.toBeNull();

    const pending = importSession();
    const request = useDialogsStore.getState().confirm;
    expect(request?.title).toBe("Загрузить сессию из файла?");
    request?.resolve(true);
    await pending;
    expect(commands.sessionSave).toHaveBeenCalledWith(expect.objectContaining({ setName: "Несохранённое" }));
    expect(commands.sessionImport).toHaveBeenCalled();
    expect(useSetStore.getState().setName).toBe("Из файла");
    expect(usePlaylistStore.getState().entries.map((e) => e.trackId)).toEqual(["/b.mp3"]);
    expect(useTracksStore.getState().tracks["/b.mp3"]).toBeDefined();
    expect(lastStepId()).toBeNull();
    stop();
  });

  it("SES-07: отказ в подтверждении ничего не загружает", async () => {
    vi.mocked(commands.sessionImport).mockClear();
    const pending = importSession();
    useDialogsStore.getState().confirm?.resolve(false);
    await pending;
    expect(commands.sessionImport).not.toHaveBeenCalled();
  });

  it("SES-08: проверка файлов обновляет статус треков плейлиста и сета", async () => {
    useTracksStore.setState({ tracks: { "/a.mp3": makeTrack("/a.mp3"), "/b.mp3": makeTrack("/b.mp3", { status: "missing" }) } });
    usePlaylistStore.setState({ entries: [{ entryId: "1", trackId: "/a.mp3" }, { entryId: "2", trackId: "/b.mp3" }] });
    vi.mocked(commands.checkTracks).mockResolvedValue(["missing", "ok"]);
    await refreshTrackStatuses();
    useTracksStore.getState().flushTracks();
    expect(useTracksStore.getState().tracks["/a.mp3"]?.status).toBe("missing");
    expect(useTracksStore.getState().tracks["/b.mp3"]?.status).toBe("ok");
  });
});
