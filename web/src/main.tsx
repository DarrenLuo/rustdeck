import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import App from "./App";
import { ensureLocaleLoaded, getCurrentLocale } from "./i18n";

const rootEl = document.getElementById("root");
if (rootEl) {
  void ensureLocaleLoaded(getCurrentLocale())
    .catch(() => undefined)
    .finally(() => {
      createRoot(rootEl).render(
        <StrictMode>
          <App />
        </StrictMode>,
      );
    });
}
