import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { WAVEFORM_HEIGHT, WaveformPlaceholder } from "@/components/WaveformPlaceholder";
import { columnRange } from "@/lib/peaksColumns";
import { formatDuration } from "@/lib/format";
import { requestVisible, usePeaks } from "@/lib/peaksService";
import { interpolatedPosition, usePlayerStore } from "@/store/player";
import type { TrackId } from "@/types";

export { WAVEFORM_HEIGHT };

const ACCENT = "#7c5cff"; // токен --color-accent
const UNPLAYED = "#5b6475";
const PLAYHEAD = "#e6e8ec";
const BAR_W = 2;
const BAR_STEP = 3;

export interface WaveformProps {
  id: TrackId;
  /** Длительность из тегов (если пиков ещё нет); точная берётся из пиков или плеера. */
  duration?: number | null;
  /** Цвет сыгранной части; этап 4 передаст цвет секции. */
  progressColor?: string;
  /** Название трека для `aria-label`. */
  label?: string;
}

export function Waveform({ id, duration: tagDuration = null, progressColor = ACCENT, label }: WaveformProps) {
  const peaks = usePeaks(id);
  const isCurrent = usePlayerStore((s) => s.trackId === id);
  const playing = usePlayerStore((s) => s.trackId === id && s.playing);
  const position = usePlayerStore((s) => (s.trackId === id ? s.position : 0));
  const stateDuration = usePlayerStore((s) => (s.trackId === id ? s.duration : null));
  const clickWaveform = usePlayerStore((s) => s.clickWaveform);
  const togglePlay = usePlayerStore((s) => s.togglePlay);

  const duration = stateDuration ?? peaks?.duration ?? tagDuration;
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [width, setWidth] = useState(0);
  const [hover, setHover] = useState<number | null>(null); // px от левого края

  useEffect(() => {
    requestVisible(id);
  }, [id]);

  useLayoutEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    setWidth(el.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const draw = useCallback(
    (pos: number) => {
      const canvas = canvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (!canvas || !ctx || width <= 0) return;
      const dpr = window.devicePixelRatio || 1;
      const h = WAVEFORM_HEIGHT;
      if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(width * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, h);
      const frac = duration && duration > 0 && isCurrent ? Math.min(1, Math.max(0, pos / duration)) : 0;
      const playedX = frac * width;
      if (peaks) {
        const n = Math.max(1, Math.floor(width / BAR_STEP));
        const mid = h / 2;
        for (let i = 0; i < n; i++) {
          const [min, max] = columnRange(peaks.peaks, i, n);
          const x = i * BAR_STEP;
          const top = mid - Math.max(Math.abs(max), Math.abs(min), 0.02) * mid;
          ctx.fillStyle = x + BAR_W <= playedX ? progressColor : UNPLAYED;
          ctx.fillRect(x, top, BAR_W, (mid - top) * 2);
        }
      }
      if (isCurrent) {
        ctx.fillStyle = PLAYHEAD;
        ctx.fillRect(Math.min(width - 1, Math.max(0, playedX - 0.5)), 0, 1.5, h);
      }
    },
    [width, peaks, duration, isCurrent, progressColor],
  );

  // Статичная отрисовка (и при паузе/перемотке).
  useLayoutEffect(() => {
    draw(position);
  }, [draw, position]);

  // Анимация только у текущего трека и только пока играет (NFR-01).
  useEffect(() => {
    if (!isCurrent || !playing) return;
    let raf = requestAnimationFrame(function frame() {
      draw(interpolatedPosition(usePlayerStore.getState(), performance.now()));
      raf = requestAnimationFrame(frame);
    });
    return () => cancelAnimationFrame(raf);
  }, [isCurrent, playing, draw]);

  const fractionAt = (clientX: number) => {
    const rect = boxRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return 0;
    return Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
  };

  const hoverWidth = boxRef.current?.clientWidth ?? width;
  const hoverTime = hover !== null && duration && hoverWidth > 0 ? formatDuration((hover / hoverWidth) * duration) : null;

  return (
    <div
      ref={boxRef}
      role="slider"
      tabIndex={0}
      data-no-dnd
      data-testid="waveform"
      aria-label={`Позиция трека ${label ?? id}`}
      aria-valuemin={0}
      aria-valuemax={Math.floor(duration ?? 0)}
      aria-valuenow={Math.floor(isCurrent ? position : 0)}
      aria-valuetext={formatDuration(isCurrent ? position : 0)}
      className="relative w-full shrink-0 cursor-pointer rounded-sm"
      style={{ height: WAVEFORM_HEIGHT }}
      onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        if (e.key === " " || e.key === "Enter") {
          e.preventDefault();
          void togglePlay(id);
        }
      }}
      onClick={(e) => {
        void clickWaveform(id, fractionAt(e.clientX), duration);
      }}
      onMouseMove={(e) => {
        const rect = boxRef.current?.getBoundingClientRect();
        if (rect) setHover(Math.min(rect.width, Math.max(0, e.clientX - rect.left)));
      }}
      onMouseLeave={() => setHover(null)}
    >
      {!peaks && <WaveformPlaceholder />}
      <canvas ref={canvasRef} aria-hidden="true" className="absolute inset-0 h-full w-full" />
      {hover !== null && (
        <>
          <div
            data-testid="waveform-hover-line"
            aria-hidden="true"
            className="pointer-events-none absolute top-0 h-full w-px bg-text/70"
            style={{ left: hover }}
          />
          {hoverTime && (
            <div
              data-testid="waveform-hover-time"
              aria-hidden="true"
              className="pointer-events-none absolute bottom-full z-10 -translate-x-1/2 rounded bg-panel-2 px-1 text-xs tabular-nums text-text shadow"
              style={{ left: Math.min(Math.max(hover, 16), Math.max(16, hoverWidth - 16)) }}
            >
              {hoverTime}
            </div>
          )}
        </>
      )}
    </div>
  );
}
