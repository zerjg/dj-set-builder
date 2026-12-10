import { createContext, useContext } from "react";

/**
 * Ширина области строк списка в px (с учётом полосы прокрутки). `null` — провайдера нет:
 * `Waveform` измеряет себя сам. Ширина дорожки = ширина списка минус горизонтальные отступы строки.
 */
export const WaveformWidthContext = createContext<number | null>(null);

export const useListWidth = () => useContext(WaveformWidthContext);
