import { CloseIcon } from "@/components/icons";
import { useToastsStore, type Toast } from "@/store/toasts";

/** Стек уведомлений в правом нижнем углу. Ошибки — `role="alert"`, остальное — `role="status"`. */
export function Toaster() {
  const toasts = useToastsStore((s) => s.toasts);
  const dismiss = useToastsStore((s) => s.dismiss);
  const pause = useToastsStore((s) => s.pause);
  const resume = useToastsStore((s) => s.resume);

  const renderToast = (t: Toast) => (
    // Таймер стоит на паузе, пока тост под курсором или в нём фокус.
    <div
      key={t.id}
      data-kind={t.kind}
      onMouseEnter={() => pause(t.id)}
      onMouseLeave={() => resume(t.id)}
      onFocus={() => pause(t.id)}
      onBlur={() => resume(t.id)}
      className={`pointer-events-auto flex items-start gap-2 rounded border bg-panel-2 px-3 py-2 text-sm shadow-lg ${
        t.kind === "error" ? "border-red-500/70" : "border-border"
      }`}
    >
      <span className="min-w-0 flex-1 break-words">{t.message}</span>
      {t.action && (
        <button
          type="button"
          onClick={() => {
            t.action?.onClick();
            dismiss(t.id);
          }}
          className="shrink-0 cursor-pointer rounded px-1 text-accent hover:underline"
        >
          {t.action.label}
        </button>
      )}
      <button
        type="button"
        aria-label="Закрыть уведомление"
        onClick={() => dismiss(t.id)}
        className="flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted hover:text-text"
      >
        <CloseIcon className="h-3.5 w-3.5" />
      </button>
    </div>
  );

  return (
    <div className="pointer-events-none fixed right-3 bottom-3 z-50 flex w-80 flex-col gap-2">
      <div role="status" aria-live="polite" className="flex flex-col gap-2">
        {toasts.filter((t) => t.kind !== "error").map(renderToast)}
      </div>
      <div role="alert" className="flex flex-col gap-2">
        {toasts.filter((t) => t.kind === "error").map(renderToast)}
      </div>
    </div>
  );
}
