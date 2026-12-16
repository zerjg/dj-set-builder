import { isTauri } from "@tauri-apps/api/core";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { initializeSession } from "@/lib/session";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import App from "./App";
import "./index.css";

const root = document.getElementById("root");
async function mount(root: HTMLElement) {
  if (isTauri()) await initializeSession();
  createRoot(root).render(
    <StrictMode>
      <ErrorBoundary>
        <App />
      </ErrorBoundary>
    </StrictMode>,
  );
}

if (root) {
  mount(root).catch((error: unknown) => console.error("Не удалось открыть приложение", error));
}
