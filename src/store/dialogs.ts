import { create } from "zustand";
import type { TrackId } from "@/types";

export interface ConfirmRequest {
  title: string;
  message: string;
  confirmLabel: string;
  resolve: (ok: boolean) => void;
}

export interface RelinkCandidate {
  path: TrackId;
  /** Размер совпадает с размером пропавшего файла (SES-08). */
  sameSize: boolean;
}

export interface RelinkRequest {
  trackId: TrackId;
  name: string;
  candidates: RelinkCandidate[];
  resolve: (path: TrackId | null) => void;
}

interface DialogsState {
  confirm: ConfirmRequest | null;
  relink: RelinkRequest | null;
}

/** Модальные диалоги вне компонентов: подтверждение и выбор файла для перепривязки. */
export const useDialogsStore = create<DialogsState>()(() => ({ confirm: null, relink: null }));

/** Показать подтверждение; повторный запрос, пока открыт прежний, отклоняется. */
export function confirm(opts: Omit<ConfirmRequest, "resolve">): Promise<boolean> {
  if (useDialogsStore.getState().confirm !== null) return Promise.resolve(false);
  return new Promise((resolve) => {
    useDialogsStore.setState({
      confirm: {
        ...opts,
        resolve: (ok) => {
          useDialogsStore.setState({ confirm: null });
          resolve(ok);
        },
      },
    });
  });
}

/** SES-08: выбрать кандидата для перепривязки; `null` — отмена. */
export function chooseRelinkCandidate(opts: Omit<RelinkRequest, "resolve">): Promise<TrackId | null> {
  if (useDialogsStore.getState().relink !== null) return Promise.resolve(null);
  return new Promise((resolve) => {
    useDialogsStore.setState({
      relink: {
        ...opts,
        resolve: (path) => {
          useDialogsStore.setState({ relink: null });
          resolve(path);
        },
      },
    });
  });
}
