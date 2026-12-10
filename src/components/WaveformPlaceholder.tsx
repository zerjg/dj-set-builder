/** TRK-05: серая заглушка дорожки. Этап 3 заменит её настоящей `Waveform` с тем же размером. */
export const WAVEFORM_HEIGHT = 28;

export function WaveformPlaceholder() {
  return (
    <div
      aria-hidden="true"
      data-testid="waveform-placeholder"
      className="w-full shrink-0 rounded-sm bg-border/60"
      style={{ height: WAVEFORM_HEIGHT }}
    />
  );
}
