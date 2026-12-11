import { afterEach, describe, expect, it, vi } from "vitest";
import { commands, events, type SessionLoad } from "@/ipc";
import { initializeSession } from "@/lib/session";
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
  },
  events: { sessionCloseRequested: { listen: vi.fn() } },
}));

afterEach(() => {
  vi.useRealTimers();
});

describe("сохранение сессии", () => {
  it("закрытие ждёт текущего автосохранения и передаёт свежий снимок со ссылочными треками", async () => {
    vi.useFakeTimers();
    const trackId = "/Музыка/трек.mp3";
    const session: NonNullable<SessionLoad["session"]> = {
      version: 2,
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
});
