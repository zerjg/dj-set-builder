import { useState } from "react";
import { BUTTON, PRIMARY_BUTTON } from "@/components/Dialogs/buttons";
import { Modal } from "@/components/Dialogs/Modal";
import { useDialogsStore, type RelinkRequest } from "@/store/dialogs";

function RelinkDialog({ request }: { request: RelinkRequest }) {
  const [chosen, setChosen] = useState(request.candidates[0]?.path ?? null);
  const single = request.candidates.length === 1;
  const anySameSize = request.candidates.some((c) => c.sameSize);
  return (
    <Modal labelledBy="relink-title" onClose={() => request.resolve(null)} className="w-[36rem]">
      <h2 id="relink-title" className="mb-2 text-base font-semibold">
        {single ? "Найден файл" : "Найдено несколько файлов"}
      </h2>
      <p className="mb-3 text-sm text-muted">
        {anySameSize
          ? `Выберите файл для трека «${request.name}».`
          : `Файлов с тем же размером нет. Найдены файлы с тем же именем для трека «${request.name}».`}
      </p>
      <fieldset className="mb-4 flex flex-col gap-1">
        <legend className="sr-only">Кандидаты</legend>
        {request.candidates.map((c) => (
          <label key={c.path} className="flex cursor-pointer items-start gap-2 text-sm">
            <input type="radio" name="relink" checked={chosen === c.path} onChange={() => setChosen(c.path)} className="mt-1 accent-accent" />
            <span className="min-w-0 flex-1 break-all">{c.path}</span>
            {!c.sameSize && <span className="shrink-0 text-xs text-muted">другой размер</span>}
          </label>
        ))}
      </fieldset>
      <div className="flex justify-end gap-2">
        <button type="button" className={BUTTON} onClick={() => request.resolve(null)}>
          Отмена
        </button>
        <button type="button" data-autofocus className={PRIMARY_BUTTON} disabled={chosen === null} onClick={() => request.resolve(chosen)}>
          Привязать
        </button>
      </div>
    </Modal>
  );
}

/** Подтверждения и выбор файла для перепривязки (SES-07, SES-08). */
export function DialogHost() {
  const confirm = useDialogsStore((s) => s.confirm);
  const relink = useDialogsStore((s) => s.relink);
  return (
    <>
      {confirm && (
        <Modal labelledBy="confirm-title" onClose={() => confirm.resolve(false)}>
          <h2 id="confirm-title" className="mb-2 text-base font-semibold">
            {confirm.title}
          </h2>
          <p className="mb-4 text-sm text-muted">{confirm.message}</p>
          <div className="flex justify-end gap-2">
            <button type="button" className={BUTTON} onClick={() => confirm.resolve(false)}>
              Отмена
            </button>
            <button type="button" data-autofocus className={PRIMARY_BUTTON} onClick={() => confirm.resolve(true)}>
              {confirm.confirmLabel}
            </button>
          </div>
        </Modal>
      )}
      {relink && <RelinkDialog key={relink.trackId} request={relink} />}
    </>
  );
}
