import { memo } from "react";
import { CloseIcon, GripIcon } from "@/components/icons";
import { WaveformPlaceholder } from "@/components/WaveformPlaceholder";
import { formatDuration } from "@/lib/format";
import { trackDisplayName } from "@/lib/trackDisplay";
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
}

function TrackRowImpl({ id, track, indent = 0, onRemove, accentColor, missing }: TrackRowProps) {
  const name = trackDisplayName(track, id);
  const duration = track?.duration;
  const isMissing = missing ?? track?.status === "missing";
  return (
    <div
      className={`flex flex-col gap-1 px-2 py-1 ${isMissing ? "opacity-50" : ""}`}
      style={{
        height: TRACK_ROW_HEIGHT,
        paddingLeft: 8 + indent,
        ...(accentColor ? { borderLeft: `3px solid ${accentColor}` } : null),
      }}
    >
      <div className="flex h-5 items-center gap-2">
        {/* Этап 4: перетаскивание (TRK-06) */}
        <GripIcon className="h-4 w-4 shrink-0 cursor-grab text-muted" />
        <span className="min-w-0 flex-1 truncate text-sm" title={track?.path ?? id}>
          {name}
        </span>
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
      <WaveformPlaceholder />
    </div>
  );
}

export const TrackRow = memo(TrackRowImpl);
