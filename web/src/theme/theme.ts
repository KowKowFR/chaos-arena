import { useSyncExternalStore } from "react";

export type Theme = "light" | "dark";

/**
 * localStorage key of the user's explicit choice. Absent until the user
 * toggles: the theme then follows the system preference.
 * The inline script in index.html reads the same key before first paint.
 */
export const THEME_STORAGE_KEY = "chaos-arena:theme";

// design/tokens.css: `.ca` on the root element, plus `.dark` for the dark theme.
const DARK_CLASS = "dark";
const SYSTEM_DARK_QUERY = "(prefers-color-scheme: dark)";

const listeners = new Set<() => void>();

function storedTheme(): Theme | null {
  try {
    const value = window.localStorage.getItem(THEME_STORAGE_KEY);
    return value === "light" || value === "dark" ? value : null;
  } catch {
    // Storage can be blocked by the browser: behave as if nothing was stored.
    return null;
  }
}

function systemTheme(): Theme {
  return window.matchMedia(SYSTEM_DARK_QUERY).matches ? "dark" : "light";
}

function applyTheme(theme: Theme): void {
  if (theme === getTheme()) {
    return;
  }
  document.documentElement.classList.toggle(DARK_CLASS, theme === "dark");
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The theme currently displayed. */
export function getTheme(): Theme {
  return document.documentElement.classList.contains(DARK_CLASS)
    ? "dark"
    : "light";
}

/** Applies the user's choice and remembers it across visits. */
export function setTheme(theme: Theme): void {
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, theme);
  } catch {
    // Storage can be blocked by the browser: the choice still applies to this page.
  }
  applyTheme(theme);
}

/** Switches between light and dark, and remembers the result. */
export function toggleTheme(): void {
  setTheme(getTheme() === "dark" ? "light" : "dark");
}

/**
 * Applies the stored choice, or the system preference when nothing is stored,
 * then keeps the page in sync with system changes (ignored once a choice is
 * stored) and with a choice made in another tab.
 * Call once at startup. Returns a function that stops the syncing.
 */
export function initTheme(): () => void {
  const sync = () => applyTheme(storedTheme() ?? systemTheme());
  const onStorage = (event: StorageEvent) => {
    // A null key means the whole storage was cleared.
    if (event.key === THEME_STORAGE_KEY || event.key === null) {
      sync();
    }
  };

  sync();
  const systemDark = window.matchMedia(SYSTEM_DARK_QUERY);
  systemDark.addEventListener("change", sync);
  window.addEventListener("storage", onStorage);

  return () => {
    systemDark.removeEventListener("change", sync);
    window.removeEventListener("storage", onStorage);
  };
}

export interface ThemeControls {
  theme: Theme;
  setTheme: (theme: Theme) => void;
  toggleTheme: () => void;
}

/** Reads the displayed theme (re-renders when it changes) and exposes the setters. */
export function useTheme(): ThemeControls {
  const theme = useSyncExternalStore(subscribe, getTheme);
  return { theme, setTheme, toggleTheme };
}
