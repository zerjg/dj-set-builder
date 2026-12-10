/** Wry на macOS передаёт координаты в points (CSS px), на Windows — в физических пикселях. */
export function osDropPoint(x: number, y: number, dpr: number, platform: string, userAgent: string): { x: number; y: number } {
  const isMac = /mac/i.test(platform) || /macintosh|mac os x/i.test(userAgent);
  const scale = isMac ? 1 : (dpr > 0 ? dpr : 1);
  return { x: x / scale, y: y / scale };
}

/** Последовательное выполнение сохраняет порядок нескольких перетаскиваний из ОС. */
export function createDropQueue(): (job: () => Promise<void>) => void {
  let pending = Promise.resolve();
  return (job) => { pending = pending.then(job).catch((error: unknown) => { console.error("Ошибка импорта файлов", error); }); };
}
