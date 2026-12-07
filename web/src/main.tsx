import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { routes } from "./routing/routes.tsx";
import "./styles/index.css";
import { initTheme } from "./theme/theme.ts";

// The inline script in index.html already applied the theme before first
// paint; this keeps it in sync with the system and with other tabs.
initTheme();

const container = document.getElementById("root");
if (!container) {
  throw new Error("Root element #root is missing from index.html");
}

// Created once, outside React: the router owns the history subscription.
const router = createBrowserRouter(routes);

createRoot(container).render(
  <StrictMode>
    <RouterProvider router={router} />
  </StrictMode>,
);
