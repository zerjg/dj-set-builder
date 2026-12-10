/** TRK-05: серая заглушка дорожки; `Waveform` показывает её, пока нет пиков. */
export const WAVEFORM_HEIGHT = 28;

export function WaveformPlaceholder() {
  return (
    <div
      aria-hidden="true"
      data-testid="waveform-placeholder"
      className="absolute inset-0 rounded-sm bg-border/60"
      style={{ height: WAVEFORM_HEIGHT }}
    />
  );
}
