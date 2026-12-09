import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter } from "react-router";
import { RouterProvider } from "react-router/dom";
import { lang } from "./i18n/index.ts";
import { ApiProvider } from "./api/ApiProvider.tsx";
import { createApiQueryClient } from "./api/client.ts";
import { routes } from "./routing/routes.tsx";
import "./styles/index.css";
import { initTheme } from "./theme/theme.ts";

// The inline script in index.html already applied the theme before first
// paint; this keeps it in sync with the system and with other tabs.
initTheme();

// index.html ships with the same language; this keeps the two in sync.
document.documentElement.lang = lang;

const container = document.getElementById("root");
if (!container) {
  throw new Error("Root element #root is missing from index.html");
}

// Created once, outside React: the router owns the history subscription,
// the query client the cache of the referee's REST API.
const router = createBrowserRouter(routes);
const queryClient = createApiQueryClient();

createRoot(container).render(
  <StrictMode>
    <ApiProvider client={queryClient}>
      <RouterProvider router={router} />
    </ApiProvider>
  </StrictMode>,
);
