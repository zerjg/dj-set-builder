/** Столбец i из N по min/max пикам (i8 попарно); берёт экстремумы по диапазону исходных столбцов. */
export function columnRange(peaks: readonly number[], i: number, n: number): [number, number] {
  const cols = Math.floor(peaks.length / 2);
  if (cols === 0) return [0, 0];
  const from = Math.floor((i * cols) / n);
  const to = Math.max(from + 1, Math.floor(((i + 1) * cols) / n));
  let min = 127;
  let max = -128;
  for (let c = from; c < Math.min(to, cols); c++) {
    min = Math.min(min, peaks[2 * c] ?? 0);
    max = Math.max(max, peaks[2 * c + 1] ?? 0);
  }
  return [min / 128, max / 128];
}
