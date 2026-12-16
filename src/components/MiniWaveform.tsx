import { useLayoutEffect, useRef } from "react";
import { useDevicePixelRatio } from "@/lib/dpr";
import { columnRange } from "@/lib/peaksColumns";
import { usePeaks } from "@/lib/peaksService";
import type { TrackId } from "@/types";

export const MINI_WAVEFORM_WIDTH = 200;
export const MINI_WAVEFORM_HEIGHT = 16;
const COLOR = "#5b6475";

/** DND-03: статичная мини-дорожка в `DragOverlay`. Пики берутся из кэша UI, новых запросов нет. */
export function MiniWaveform({ id }: { id: TrackId }) {
  const peaks = usePeaks(id);
  const dpr = useDevicePixelRatio();
  const ref = useRef<HTMLCanvasElement>(null);

  useLayoutEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx || !peaks) return;
    const w = MINI_WAVEFORM_WIDTH;
    const h = MINI_WAVEFORM_HEIGHT;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = COLOR;
    const mid = h / 2;
    const n = Math.floor(w / 2);
    for (let i = 0; i < n; i++) {
      const [min, max] = columnRange(peaks.peaks, i, n);
      const top = Math.min(mid - 0.5, mid - max * mid);
      const bottom = Math.max(mid + 0.5, mid - min * mid);
      ctx.fillRect(i * 2, top, 1, bottom - top);
    }
  }, [peaks, dpr]);

  const size = { width: MINI_WAVEFORM_WIDTH, height: MINI_WAVEFORM_HEIGHT };
  if (!peaks) return <div aria-hidden="true" data-testid="mini-waveform-placeholder" className="rounded-sm bg-border/60" style={size} />;
  return <canvas ref={ref} aria-hidden="true" data-testid="mini-waveform" style={size} />;
}
