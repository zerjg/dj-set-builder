import { create } from "zustand";
import type { ExportStructure } from "@/ipc";
import { commands } from "@/ipc";
import { errorMessage } from "@/lib/errors";
import { pushToast } from "@/store/toasts";

export interface SettingsState {
  /** Выбранное устройство вывода; `null` — системное по умолчанию (PLY-08). Сохранение — этап 6. */
  audioDevice: string | null;
  exportStructure: ExportStructure;
  setExportStructure: (value: ExportStructure) => void;
  /** CFG-01: переключает вывод в Rust; при ошибке выбор не меняется, показывается тост. */
  selectAudioDevice: (name: string | null) => Promise<void>;
  /** Сброс на системное без вызова Rust (устройство пропало, Rust уже переключился). */
  resetAudioDevice: () => void;
}

export const useSettingsStore = create<SettingsState>()((set) => ({
  audioDevice: null,
  exportStructure: "both",
  setExportStructure: (exportStructure) => set({ exportStructure }),
  selectAudioDevice: async (name) => {
    try {
      await commands.setAudioDevice(name);
      set({ audioDevice: name });
    } catch (e) {
      pushToast({ kind: "error", message: errorMessage(e, "Не удалось переключить аудиовыход") });
    }
  },
  resetAudioDevice: () => set({ audioDevice: null }),
}));
