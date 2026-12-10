import { create } from "zustand";
import { commands, events } from "@/ipc";
import type { DeviceLostEvent, PlayerEndedEvent, PlayerStateEvent } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { subscribeAll, type Subscriptions } from "@/lib/subscriptions";
import { useSettingsStore } from "@/store/settings";
import { pushToast, useToastsStore } from "@/store/toasts";
import { useTracksStore } from "@/store/tracks";
import type { TrackId } from "@/types";

/** Громкость по умолчанию (PLY-07; сохранение между запусками — этап 6). */
export const DEFAULT_VOLUME = 0.9;
/** PLY-10: через сколько мс загрузки показывается «Загрузка трека…». */
export const LOADING_TOAST_DELAY_MS = 500;
export const LOADING_TOAST_MESSAGE = "Загрузка трека…";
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
  /** PLY-10: файл `trackId` открывается (облако, медленный носитель), звука ещё нет. */
  loading: boolean;
  /** 0…1. */
  volume: number;
  /** PLY-02/03, D-05: клик по дорожке. `fraction` 0…1; `knownDuration` — длительность из пиков/тегов. */
  clickWaveform: (id: TrackId, fraction: number, knownDuration?: number | null) => Promise<void>;
  /**
   * Перемотка в секундах (PLY-03): играющий трек перематывается (`player_seek`), иначе трек запускается
   * с этой позиции (`player_play`: другой, на паузе, доигравший).
   */
  seekTo: (id: TrackId, seconds: number) => Promise<void>;
  /** KEY-04: перемотка текущего трека без запуска (`player_seek`; у доигравшего Rust тоже только меняет позицию). */
  seekCurrent: (seconds: number) => Promise<void>;
  /** PLY-04, PLY-10: кнопка ▶/⏸. */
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
  /** Остановка запрошена из UI: следующий `player:state` с пустым треком — не сбой. */
  let stopRequested = false;
  let volumeTimer: ReturnType<typeof setTimeout> | null = null;
  let pendingVolume: number | null = null;

  /** Выполняет команду; ошибка `AppError` показывается тостом. */
  const run = async (command: () => Promise<unknown>): Promise<void> => {
    try {
      await command();
    } catch (e) {
      // Устаревший запрос (D-22): его заменил более новый — не ошибка.
      if (typeof e === "object" && e !== null && "code" in e && e.code === "superseded") return;
      pushToast({ kind: "error", message: errorMessage(e, "Не удалось выполнить команду плеера") });
    }
  };

  let loadingTimer: ReturnType<typeof setTimeout> | null = null;
  let loadingToast: number | null = null;
  let loadingTrack: TrackId | null = null;

  /** PLY-10: тост «Загрузка трека…» при `loading` дольше 0,5 с; снимается по `loading=false` или смене трека. */
  const syncLoading = (evt: PlayerStateEvent) => {
    const track = evt.loading ? evt.trackId : null;
    if (track === loadingTrack) return;
    loadingTrack = track;
    if (loadingTimer !== null) clearTimeout(loadingTimer);
    loadingTimer = null;
    if (loadingToast !== null) useToastsStore.getState().dismiss(loadingToast);
    loadingToast = null;
    if (track === null) return;
    loadingTimer = setTimeout(() => {
      loadingTimer = null;
      loadingToast = pushToast({ message: LOADING_TOAST_MESSAGE, timeoutMs: 0 });
    }, LOADING_TOAST_DELAY_MS);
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
    loading: false,
    position: 0,
    duration: null,
    updatedAt: 0,
    volume: DEFAULT_VOLUME,

    seekTo: async (id, seconds) => {
      const s = get();
      if (s.trackId === id && s.playing) await run(() => commands.playerSeek(seconds));
      else await run(() => commands.playerPlay(id, seconds));
    },

    seekCurrent: (seconds) => run(() => commands.playerSeek(seconds)),

    clickWaveform: async (id, fraction, knownDuration) => {
      const f = clamp01(fraction);
      const s = get();
      const current = s.trackId === id;
      // D-20: шкала дорожки — длительность из пиков (её передаёт `Waveform`); длительность плеера — запасная.
      const duration =
        knownDuration ?? (current ? s.duration : null) ?? useTracksStore.getState().tracks[id]?.duration ?? null;
      // PLY-03: играющий трек перематывается; без длительности перематывать некуда.
      if (current && s.playing && duration === null) return;
      // PLY-02, D-05, PLY-03: остальные случаи запускают с позиции клика; без длительности (TRK-05) — с начала.
      await get().seekTo(id, duration === null ? 0 : f * duration);
    },

    togglePlay: async (id) => {
      const s = get();
      // PLY-10: пока трек загружается, ⏸ отменяет загрузку.
      if (s.trackId === id && s.loading) {
        stopRequested = true;
        await run(() => commands.playerStop());
      }
      else if (s.trackId === id) await run(() => commands.playerToggle());
      else await run(() => commands.playerPlay(id, 0));
    },

    setVolume: (v) => {
      const volume = clamp01(v);
      set({ volume });
      if (volumeTimer === null) sendVolume(volume);
      else pendingVolume = volume;
    },

    applyState: (evt) => {
      syncLoading(evt);
      const prev = get();
      // §8.3: трек сброшен во время игры без `player:ended` и без остановки из UI — сбой
      // (декодер, недоступный файл при смене устройства). Причину Rust не передаёт.
      // Любой будущий вызов `playerStop` во время игры должен выставлять `stopRequested`.
      if (prev.trackId !== null && prev.playing && evt.trackId === null && !stopRequested) {
        pushToast({ kind: "error", message: "Воспроизведение прервано" });
      }
      stopRequested = false;
      set({
        trackId: evt.trackId,
        playing: evt.playing,
        loading: evt.loading,
        position: evt.position ?? 0,
        duration: evt.duration,
        updatedAt: now(),
      });
    },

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
