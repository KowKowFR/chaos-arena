import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.tsx";
import "./styles/index.css";
import { initTheme } from "./theme/theme.ts";

// The inline script in index.html already applied the theme before first
// paint; this keeps it in sync with the system and with other tabs.
initTheme();

const container = document.getElementById("root");
if (!container) {
  throw new Error("Root element #root is missing from index.html");
}

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
