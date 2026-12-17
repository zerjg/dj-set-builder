/** Платформа по данным webview: macOS или нет (Windows). */
export function isMac(): boolean {
  return /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent);
}

/** Название системного файлового менеджера для подписей (EXP-07). */
export function fileManagerName(): "Finder" | "Explorer" {
  return isMac() ? "Finder" : "Explorer";
}
