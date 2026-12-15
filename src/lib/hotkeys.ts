import { removeSelected } from "@/lib/entryActions";
import { isEditableTarget } from "@/lib/keyboard";
import { redo, undo } from "@/store/history";
import { interpolatedPosition, usePlayerStore } from "@/store/player";
import { useSelectionStore } from "@/store/selection";

/** KEY-04: шаг перемотки, секунды. */
export const ARROW_SEEK_S = 10;

/** Элементы, которым стрелки нужны самим (регулятор громкости, дорожка, группы радиокнопок, списки). */
const OWN_ARROWS = "input, select, textarea, [role=slider], [role=radiogroup], [role=radio], [role=listbox], [role=tablist], [role=menu], [role=tree]";
/** Элементы, которые пробел активирует сам. */
const OWN_SPACE = "button, input, select, [role=button], [role=slider]";

function isMac(): boolean {
  return /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent);
}

function within(target: EventTarget | null, selector: string): boolean {
  return target instanceof Element && target.closest(selector) !== null;
}

/**
 * Глобальные горячие клавиши (§6.10). Пропускаются события с `defaultPrevented`, ввод в полях
 * и всё, пока открыт модальный диалог: его клавиши принадлежат ему.
 */
export function handleHotkey(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing) return;
  if (document.querySelector('[aria-modal="true"]')) return;
  const { target } = event;
  if (isEditableTarget(target)) return;

  const mod = isMac() ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  // KEY-03. `code`, а не `key`: работает в любой раскладке (в русской `key` — «я»).
  if (mod && !event.altKey && event.code === "KeyZ") {
    event.preventDefault();
    if (event.shiftKey) redo();
    else undo();
    return;
  }
  if (event.metaKey || event.ctrlKey || event.altKey) return;

  switch (event.key) {
    case " ": {
      // KEY-01.
      if (within(target, OWN_SPACE)) return;
      const player = usePlayerStore.getState();
      if (player.trackId === null) return;
      event.preventDefault();
      void player.togglePlay(player.trackId);
      return;
    }
    case "Delete":
    case "Backspace":
      // KEY-02.
      if (removeSelected()) event.preventDefault();
      return;
    case "ArrowLeft":
    case "ArrowRight": {
      // KEY-04: только у играющего трека.
      if (within(target, OWN_ARROWS)) return;
      const player = usePlayerStore.getState();
      if (player.trackId === null || !player.playing || player.loading) return;
      event.preventDefault();
      const step = event.key === "ArrowLeft" ? -ARROW_SEEK_S : ARROW_SEEK_S;
      const position = interpolatedPosition(player, performance.now()) + step;
      const max = player.duration ?? Infinity;
      void player.seekCurrent(Math.min(max, Math.max(0, position)));
      return;
    }
    case "Escape": {
      // KEY-05: отмену перетаскивания выполняет dnd-kit (PointerSensor).
      const selection = useSelectionStore.getState();
      if (selection.selected !== null) {
        event.preventDefault();
        selection.clear();
      }
      return;
    }
  }
}

/** Подключить обработчик на `window`; возвращает отписку. */
export function installHotkeys(): () => void {
  window.addEventListener("keydown", handleHotkey);
  return () => window.removeEventListener("keydown", handleHotkey);
}
