import { DragHandle, type DragData } from "@/components/DragDrop/DragDrop";
import { memo } from "react";
import { CloseIcon, GripIcon, PauseIcon, PlayIcon } from "@/components/icons";
import { Waveform } from "@/components/Waveform";
import { formatDuration } from "@/lib/format";
import { findInLibrary, pickFileFor } from "@/lib/relink";
import { trackDisplayName } from "@/lib/trackDisplay";
import { usePlayerStore } from "@/store/player";
import type { Track, TrackId } from "@/types";

/** Фиксированная высота строки (нужна виртуализации): 4 + 20 + 4 + 28 + 4. */
export const TRACK_ROW_HEIGHT = 60;

/** Показ неизвестной длительности (трек без тегов или ещё не прочитан). */
export const UNKNOWN_DURATION = "–:––";

export interface TrackRowProps {
  id: TrackId;
  /** `undefined` — трека нет в реестре; название берётся из `id`. */
  track: Track | undefined;
  /** Левый отступ в px (вложенность в дереве библиотеки). */
  indent?: number;
  /** Кнопка × (плейлист и сет); без обработчика не показывается. */
  onRemove?: () => void;
  /** TRK-08, этап 4: цвет секции. */
  accentColor?: string;
  /** Файл пропал (этап 6): строка приглушается. */
  missing?: boolean;
  dragData?: DragData;
  /** TRK-09: строка выделена (плейлист и сет). */
  selected?: boolean;
  /** TRK-09: клик по названию выделяет строку. */
  onSelect?: () => void;
  /** SES-08: у пропавшего файла показываются «Указать файл…» и «Найти в библиотеке» (плейлист и сет). */
  relinkable?: boolean;
}

function TrackRowImpl({ id, track, indent = 0, onRemove, accentColor, missing, dragData, selected = false, onSelect, relinkable = false }: TrackRowProps) {
  const name = trackDisplayName(track, id);
  const duration = track?.duration;
  const isCurrent = usePlayerStore((s) => s.trackId === id);
  const playing = usePlayerStore((s) => s.trackId === id && s.playing);
  const loading = usePlayerStore((s) => s.trackId === id && s.loading);
  const buttonLabel = loading ? "Отменить загрузку" : playing ? "Пауза" : "Играть";
  const togglePlay = usePlayerStore((s) => s.togglePlay);
  const isMissing = missing ?? track?.status === "missing";
  return (
    <div
      data-selected={selected || undefined}
      className={`group flex flex-col gap-1 px-2 py-1 ${selected ? "outline-2 -outline-offset-2 outline-accent" : ""}`}
      style={{
        height: TRACK_ROW_HEIGHT,
        paddingLeft: 8 + indent,
        ...(accentColor ? { borderLeft: `3px solid ${accentColor}`, backgroundColor: `${accentColor}18` } : null),
      }}
    >
      <div className={`flex h-5 items-center gap-2 ${isMissing ? "opacity-50" : ""}`}>
        {dragData ? <DragHandle data={dragData} onSelect={onSelect} selected={selected}><GripIcon className="h-4 w-4 shrink-0 text-muted" /><span className="min-w-0 truncate text-sm" title={track?.path ?? id}>{name}</span></DragHandle> : <GripIcon className="h-4 w-4 shrink-0 cursor-grab text-muted" />}
        <button
          type="button"
          disabled={isMissing}
          data-testid="play-button"
          data-current={isCurrent}
          data-loading={loading}
          aria-busy={loading}
          aria-label={`${buttonLabel}: ${name}`}
          title={buttonLabel}
          onClick={() => {
            void togglePlay(id);
          }}
          className={`flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-text hover:bg-panel-2 focus-visible:opacity-100 ${
            isCurrent ? "opacity-100" : "opacity-0 group-focus-within:opacity-100 group-hover:opacity-100"
          }`}
        >
          {loading ? (
            <span
              data-testid="play-spinner"
              aria-hidden="true"
              className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-muted border-t-text"
            />
          ) : playing ? (
            <PauseIcon className="h-3.5 w-3.5" />
          ) : (
            <PlayIcon className="h-3.5 w-3.5" />
          )}
        </button>
        {!dragData && <span className="min-w-0 flex-1 truncate text-sm" title={track?.path ?? id}>{name}</span>}
        {isMissing && <span className="text-xs text-muted">Файл не найден</span>}
        <span className="shrink-0 text-xs tabular-nums text-muted">
          {typeof duration === "number" ? formatDuration(duration) : UNKNOWN_DURATION}
        </span>
        {onRemove && (
          <button
            type="button"
            onClick={onRemove}
            aria-label={`Убрать «${name}»`}
            title="Убрать"
            className="flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted hover:bg-panel-2 hover:text-text"
          >
            <CloseIcon className="h-3.5 w-3.5" />
          </button>
        )}
      </div>
      {isMissing ? (
        relinkable ? (
          <div className="flex h-7 items-center gap-2 rounded bg-panel-2 px-2 text-xs">
            <button type="button" onClick={() => void pickFileFor(id)} className="cursor-pointer rounded px-1 text-accent hover:underline">
              Указать файл…
            </button>
            <button type="button" onClick={() => void findInLibrary(id)} className="cursor-pointer rounded px-1 text-accent hover:underline">
              Найти в библиотеке
            </button>
          </div>
        ) : (
          <div className="h-7 rounded bg-panel-2" aria-label="Дорожка недоступна" />
        )
      ) : <Waveform id={id} duration={duration} progressColor={accentColor} label={name} inset={16 + indent + (accentColor ? 3 : 0)} />}
    </div>
  );
}

export const TrackRow = memo(TrackRowImpl);
