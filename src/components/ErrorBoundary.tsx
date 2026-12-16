import { Component, type ErrorInfo, type ReactNode } from "react";

interface State {
  error: Error | null;
}

/**
 * Сбой отрисовки не оставляет пустое окно: показывается сообщение и кнопка перезагрузки.
 * Сессия на диске не трогается: последнее автосохранение остаётся (SES-01), после перезагрузки
 * состояние восстанавливается из него (D-18).
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Сбой интерфейса", error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (error === null) return this.props.children;
    return (
      <div role="alert" className="flex h-full flex-col items-center justify-center gap-3 bg-bg p-8 text-center text-text">
        <h1 className="text-lg font-semibold">Что-то пошло не так</h1>
        <p className="max-w-lg text-sm text-muted">
          Интерфейс остановился из-за ошибки. Сет и плейлист сохранены автоматически, после перезагрузки окна они восстановятся.
        </p>
        <pre className="max-h-40 max-w-lg overflow-auto rounded bg-panel-2 p-2 text-left text-xs whitespace-pre-wrap text-muted">{error.message}</pre>
        <button
          type="button"
          onClick={() => window.location.reload()}
          className="cursor-pointer rounded border border-accent bg-accent px-3 py-1 text-sm text-white hover:brightness-110"
        >
          Перезагрузить окно
        </button>
      </div>
    );
  }
}
