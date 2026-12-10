/**
 * Контракт глобальных хоткеев (SPEC §6.10, этап 4): обработчик на window/document
 * обязан сначала проверить `isEditableTarget(e.target)` и при `true` ничего не делать
 * (пробел, Esc, Delete, Cmd/Ctrl+Z в поле ввода принадлежат полю).
 * Поля ввода, в свою очередь, вызывают `stopPropagation()` для клавиш, которые обработали сами.
 */
export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  // jsdom не вычисляет isContentEditable — проверяем атрибут явно.
  const ce = target.getAttribute("contenteditable");
  if (ce !== null && ce.toLowerCase() !== "false") return true;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}
