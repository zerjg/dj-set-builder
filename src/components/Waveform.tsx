import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { WAVEFORM_HEIGHT, WaveformPlaceholder } from "@/components/WaveformPlaceholder";
import { useDevicePixelRatio } from "@/lib/dpr";
import { formatDuration } from "@/lib/format";
import { columnRange } from "@/lib/peaksColumns";
import { requestVisible, usePeaks } from "@/lib/peaksService";
import { useListWidth } from "@/lib/waveformWidth";
import { interpolatedPosition, usePlayerStore } from "@/store/player";
import type { TrackId } from "@/types";

export { WAVEFORM_HEIGHT };

const ACCENT = "#7c5cff"; // токен --color-accent
const UNPLAYED = "#5b6475";
const PLAYHEAD = "#e6e8ec";
const BAR_W = 2;
const BAR_STEP = 3;
/** Шаг клавиш ←/→ (KEY-04), секунды. */
export const SEEK_STEP_S = 10;

export interface WaveformProps {
  id: TrackId;
  /** Длительность из тегов (если пиков ещё нет); точная берётся из пиков или плеера. */
  duration?: number | null;
  /** Цвет сыгранной части; этап 4 передаст цвет секции. */
  progressColor?: string;
  /** Название трека для `aria-label`. */
  label?: string;
  /**
   * Горизонтальные отступы строки вокруг дорожки, px. Если список даёт общую ширину
   * (`WaveformWidthProvider`), ширина дорожки = ширина списка − `inset`; иначе дорожка меряет себя сама.
   */
  inset?: number;
}

export function Waveform({ id, duration: tagDuration = null, progressColor = ACCENT, label, inset = 0 }: WaveformProps) {
  const peaks = usePeaks(id);
  const isCurrent = usePlayerStore((s) => s.trackId === id);
  const playing = usePlayerStore((s) => s.trackId === id && s.playing);
  const position = usePlayerStore((s) => (s.trackId === id ? s.position : 0));
  const stateDuration = usePlayerStore((s) => (s.trackId === id ? s.duration : null));
  const clickWaveform = usePlayerStore((s) => s.clickWaveform);
  const togglePlay = usePlayerStore((s) => s.togglePlay);
  const seekCurrent = usePlayerStore((s) => s.seekCurrent);
  const dpr = useDevicePixelRatio();

  // D-20: единая шкала дорожки — длительность из пиков; длительность плеера и теги — пока пиков нет.
  const duration = peaks?.duration ?? stateDuration ?? tagDuration;
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const listWidth = useListWidth();
  const [ownWidth, setOwnWidth] = useState(0);
  const width = listWidth !== null ? Math.max(0, listWidth - inset) : ownWidth;
  const [hover, setHover] = useState<{ x: number; frac: number } | null>(null);

  // Пики есть всегда, пока строка смонтирована; если их нет (первый показ, пики сброшены) — запрос.
  useEffect(() => {
    if (!peaks) requestVisible(id);
  }, [id, peaks]);

  // Запасной вариант без провайдера списка: свой ResizeObserver.
  const selfMeasure = listWidth === null;
  useLayoutEffect(() => {
    const el = boxRef.current;
    if (!el || !selfMeasure) return;
    setOwnWidth(el.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => setOwnWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, [selfMeasure]);

  const draw = useCallback(
    (pos: number) => {
      const canvas = canvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (!canvas || !ctx || width <= 0) return;
      const h = WAVEFORM_HEIGHT;
      if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(width * dpr);
        canvas.height = Math.round(h * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, h);
      const frac = duration && duration > 0 && isCurrent ? Math.min(1, Math.max(0, pos / duration)) : 0;
      const playedX = frac * width;
      const mid = h / 2;
      if (peaks) {
        const n = Math.max(1, Math.floor(width / BAR_STEP));
        for (let i = 0; i < n; i++) {
          const [min, max] = columnRange(peaks.peaks, i, n);
          const x = i * BAR_STEP;
          // Несимметрично, как в данных: max вверх от оси, min вниз; минимум 1 px, чтобы тишина была видна.
          const top = Math.min(mid - 0.5, mid - max * mid);
          const bottom = Math.max(mid + 0.5, mid - min * mid);
          ctx.fillStyle = x + BAR_W <= playedX ? progressColor : UNPLAYED;
          ctx.fillRect(x, top, BAR_W, bottom - top);
        }
      } else if (playedX > 0) {
        // Заглушка (TRK-05): прогресс заливается поверх серого фона.
        ctx.globalAlpha = 0.4;
        ctx.fillStyle = progressColor;
        ctx.fillRect(0, 0, playedX, h);
        ctx.globalAlpha = 1;
      }
      if (isCurrent) {
        ctx.fillStyle = PLAYHEAD;
        ctx.fillRect(Math.min(width - 1, Math.max(0, playedX - 0.5)), 0, 1.5, h);
      }
    },
    [width, dpr, peaks, duration, isCurrent, progressColor],
  );

  // Статичная отрисовка (пауза, перемотка, смена данных). Пока играет, кадры рисует rAF-цикл ниже.
  useLayoutEffect(() => {
    if (isCurrent && playing) return;
    draw(position);
  }, [draw, position, isCurrent, playing]);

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

  const onKeyDown = (e: React.KeyboardEvent) => {
    // Этап 4: глобальный обработчик KEY-01 (пробел и др.) должен пропускать события с `defaultPrevented`.
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      void togglePlay(id);
      return;
    }
    if (!isCurrent || !duration) return;
    const s = usePlayerStore.getState();
    const now = interpolatedPosition(s, performance.now());
    let target: number | null = null;
    if (e.key === "ArrowLeft") target = now - SEEK_STEP_S;
    else if (e.key === "ArrowRight") target = now + SEEK_STEP_S;
    else if (e.key === "Home") target = 0;
    else if (e.key === "End") target = duration;
    if (target === null) return;
    e.preventDefault();
    e.stopPropagation();
    void seekCurrent(Math.min(duration, Math.max(0, target)));
  };

  const hoverTime = hover && duration ? formatDuration(hover.frac * duration) : null;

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
      onKeyDown={onKeyDown}
      onClick={(e) => {
        void clickWaveform(id, fractionAt(e.clientX), duration);
      }}
      onMouseMove={(e) => {
        const rect = boxRef.current?.getBoundingClientRect();
        if (rect && rect.width > 0) {
          const x = Math.min(rect.width, Math.max(0, e.clientX - rect.left));
          setHover({ x, frac: x / rect.width });
        }
      }}
      onMouseLeave={() => setHover(null)}
    >
      {!peaks && <WaveformPlaceholder />}
      <canvas ref={canvasRef} aria-hidden="true" className="absolute inset-0 h-full w-full" />
      {hover && (
        <>
          <div
            data-testid="waveform-hover-line"
            aria-hidden="true"
            className="pointer-events-none absolute top-0 h-full w-px bg-text/70"
            style={{ left: hover.x }}
          />
          {hoverTime && (
            <div
              data-testid="waveform-hover-time"
              aria-hidden="true"
              className="pointer-events-none absolute bottom-full z-10 -translate-x-1/2 rounded bg-panel-2 px-1 text-xs tabular-nums text-text shadow"
              style={{ left: Math.min(Math.max(hover.x, 16), Math.max(16, (width || hover.x) - 16)) }}
            >
              {hoverTime}
            </div>
          )}
        </>
      )}
    </div>
  );
}
