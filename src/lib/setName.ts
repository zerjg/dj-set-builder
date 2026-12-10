/** Название сета по умолчанию (EXP-02): `Ecstatic Dance YYYY-MM-DD` по локальной дате. */
export function defaultSetName(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `Ecstatic Dance ${y}-${m}-${d}`;
}

/** Нормализация введённого названия: trim; пустое -> null (не сохранять). */
export function normalizeSetName(raw: string): string | null {
  const t = raw.trim();
  return t === "" ? null : t;
}
