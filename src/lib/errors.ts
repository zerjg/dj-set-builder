/** Текст ошибки для пользователя: `AppError.message` либо запасной вариант. */
export function errorMessage(e: unknown, fallback = "Не удалось выполнить операцию"): string {
  if (typeof e === "object" && e !== null && "message" in e && typeof e.message === "string" && e.message) {
    return e.message;
  }
  if (typeof e === "string" && e) return e;
  return fallback;
}
