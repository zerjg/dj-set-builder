import { create } from "zustand";
import { commands, events } from "@/ipc";
import type { DeviceLostEvent, PlayerEndedEvent, PlayerStateEvent } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { subscribeAll, type Subscriptions } from "@/lib/subscriptions";
import { useSettingsStore } from "@/store/settings";
import { pushToast } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import type { TrackId } from "@/types";

/** Громкость по умолчанию (PLY-07; сохранение между запусками — этап 6). */
export const DEFAULT_VOLUME = 0.9;
/** Минимальный интервал между вызовами `player_set_volume` при движении ползунка. */
export const VOLUME_THROTTLE_MS = 50;

export interface PlayerSnapshot {
  playing: boolean;
  /** Секунды на момент `updatedAt`. */
  position: number;
  duration: number | null;
  /** `performance.now()` при последнем `player:state`. */
  updatedAt: number;
}

/** Позиция с интерполяцией между событиями `player:state` (§8.3); зажата длительностью. */
export function interpolatedPosition(state: PlayerSnapshot, now: number): number {
  if (!state.playing) return state.position;
  const pos = Math.max(0, state.position + (now - state.updatedAt) / 1000);
  return state.duration !== null ? Math.min(pos, state.duration) : pos;
}

export interface PlayerStoreState extends PlayerSnapshot {
  /** PLY-09: при запуске `null`. */
  trackId: TrackId | null;
  /** 0…1. */
  volume: number;
  /** PLY-02/03, D-05: клик по дорожке. `fraction` 0…1; `knownDuration` — длительность из пиков/тегов. */
  clickWaveform: (id: TrackId, fraction: number, knownDuration?: number | null) => Promise<void>;
  /** PLY-04: кнопка ▶/⏸. */
  togglePlay: (id: TrackId) => Promise<void>;
  /** PLY-07: сразу в стор, в Rust — с троттлингом. */
  setVolume: (v: number) => void;
  applyState: (evt: PlayerStateEvent) => void;
  applyEnded: (evt: PlayerEndedEvent) => void;
  applyDeviceLost: (evt: DeviceLostEvent) => void;
  /** Подписка на `player:*`. Повторный вызов при активной подписке возвращает ту же. */
  init: () => Subscriptions;
}

const clamp01 = (v: number) => (Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0);

const now = () => performance.now();

let activeInit: Subscriptions | null = null;

export const usePlayerStore = create<PlayerStoreState>()((set, get) => {
  let volumeTimer: ReturnType<typeof setTimeout> | null = null;
  let pendingVolume: number | null = null;

  /** Выполняет команду; ошибка `AppError` показывается тостом. */
  const run = async (command: () => Promise<unknown>): Promise<void> => {
    try {
      await command();
    } catch (e) {
      pushToast({ kind: "error", message: errorMessage(e, "Не удалось выполнить команду плеера") });
    }
  };

  const sendVolume = (v: number) => {
    void run(() => commands.playerSetVolume(v));
    volumeTimer = setTimeout(() => {
      volumeTimer = null;
      if (pendingVolume !== null) {
        const next = pendingVolume;
        pendingVolume = null;
        sendVolume(next);
      }
    }, VOLUME_THROTTLE_MS);
  };

  return {
    trackId: null,
    playing: false,
    position: 0,
    duration: null,
    updatedAt: 0,
    volume: DEFAULT_VOLUME,

    clickWaveform: async (id, fraction, knownDuration) => {
      const f = clamp01(fraction);
      const s = get();
      if (s.trackId === id) {
        // PLY-03: перемотка; пауза остаётся паузой.
        const duration = s.duration ?? knownDuration ?? useTracksStore.getState().tracks[id]?.duration ?? null;
        if (duration === null) return;
        await run(() => commands.playerSeek(f * duration));
        return;
      }
      // PLY-02, D-05: другой трек сразу запускается с позиции клика; без длительности (TRK-05) — с начала.
      const duration = knownDuration ?? useTracksStore.getState().tracks[id]?.duration ?? null;
      await run(() => commands.playerPlay(id, duration === null ? 0 : f * duration));
    },

    togglePlay: async (id) => {
      if (get().trackId === id) await run(() => commands.playerToggle());
      else await run(() => commands.playerPlay(id, 0));
    },

    setVolume: (v) => {
      const volume = clamp01(v);
      set({ volume });
      if (volumeTimer === null) sendVolume(volume);
      else pendingVolume = volume;
    },

    applyState: (evt) =>
      set({
        trackId: evt.trackId,
        playing: evt.playing,
        position: evt.position ?? 0,
        duration: evt.duration,
        updatedAt: now(),
      }),

    applyEnded: (evt) =>
      set((s) =>
        s.trackId === evt.trackId
          ? { playing: false, position: s.duration ?? s.position, updatedAt: now() }
          : s,
      ),

    applyDeviceLost: (evt) => {
      pushToast({
        kind: "info",
        message: `Аудиоустройство «${evt.name}» недоступно, звук переключён на системный выход`,
      });
      useSettingsStore.getState().resetAudioDevice();
    },

    init: () => {
      if (activeInit) return activeInit;
      const subs = subscribeAll([
        () => events.playerState.listen((e) => get().applyState(e.payload)),
        () => events.playerEnded.listen((e) => get().applyEnded(e.payload)),
        () => events.playerDeviceLost.listen((e) => get().applyDeviceLost(e.payload)),
      ]);
      const handle: Subscriptions = {
        ready: subs.ready.catch((e: unknown) => {
          if (activeInit === handle) activeInit = null;
          console.error("Не удалось подписаться на события плеера", e);
          throw e;
        }),
        dispose: () => {
          if (activeInit === handle) activeInit = null;
          subs.dispose();
        },
      };
      activeInit = handle;
      // Rust стартует со своей громкостью: синхронизируем с UI (значение по умолчанию до этапа 6).
      commands.playerSetVolume(get().volume).catch((e: unknown) => console.error("player_set_volume", e));
      return handle;
    },
  };
});
