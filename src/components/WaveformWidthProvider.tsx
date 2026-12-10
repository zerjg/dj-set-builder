import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { WaveformWidthContext } from "@/lib/waveformWidth";

/**
 * Один `ResizeObserver` на контейнер списка вместо сотен (по одному на строку). Измеряется
 * прокручиваемая область Virtuoso (`clientWidth` без полосы прокрутки), а если её нет — сам
 * контейнер; каждая строка вычитает свои отступы (`inset`). Измерение — в колбэке наблюдателя,
 * не во время рендера.
 */
export function WaveformWidthProvider({ children, className }: { children: ReactNode; className?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState<number | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const scroller = el.querySelector<HTMLElement>("[data-virtuoso-scroller]");
      if (scroller) ro?.observe(scroller); // повторный observe безвреден; полоса прокрутки меняет clientWidth
      setWidth((scroller ?? el).clientWidth);
    };
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    ro?.observe(el);
    measure();
    return () => ro?.disconnect();
  }, []);

  return (
    <WaveformWidthContext.Provider value={width}>
      <div ref={ref} className={className}>
        {children}
      </div>
    </WaveformWidthContext.Provider>
  );
}
