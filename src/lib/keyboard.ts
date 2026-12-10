/**
 * Контракт глобальных хоткеев (SPEC §6.10, этап 4): обработчик на window/document
 * обязан сначала проверить `isEditableTarget(e.target)` и при `true` ничего не делать
 * (пробел, Esc, Delete, Cmd/Ctrl+Z в поле ввода принадлежат полю).
 * Поля ввода, в свою очередь, вызывают `stopPropagation()` для клавиш, которые обработали сами.
 *
 * Нетекстовые `input` (range, checkbox, radio, button и т.п.) редактируемыми не считаются,
 * чтобы пробел (KEY-01) работал при фокусе на регуляторе громкости. Следствие: стрелки ← / →
 * глобальный обработчик перехватит и при фокусе на range; поэтому на этапе 4 обработчик KEY-04
 * должен дополнительно проверять `input[type=range]` и пропускать такое событие, чтобы стрелки двигали ползунок.
 */
const NON_TEXT_INPUT_TYPES = new Set(["range", "checkbox", "radio", "button", "submit", "reset", "color", "file", "image"]);

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  // jsdom не вычисляет isContentEditable — проверяем атрибут явно.
  const ce = target.getAttribute("contenteditable");
  if (ce !== null && ce.toLowerCase() !== "false") return true;
  if (target instanceof HTMLInputElement) {
    // `type` нормализуется: отсутствующий и неизвестный тип дают "text".
    return !NON_TEXT_INPUT_TYPES.has(target.type.toLowerCase());
  }
  const tag = target.tagName;
  return tag === "TEXTAREA" || tag === "SELECT";
}
