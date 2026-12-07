import { vi } from "vitest";

type ChangeListener = (event: MediaQueryListEvent) => void;

/**
 * jsdom has no `matchMedia`. Installs a fake `prefers-color-scheme` the test
 * controls; `vi.unstubAllGlobals()` removes it.
 */
export function fakeSystemTheme(initial: "light" | "dark") {
  let dark = initial === "dark";
  const listeners = new Set<ChangeListener>();

  vi.stubGlobal("matchMedia", (query: string) => ({
    media: query,
    get matches() {
      return dark;
    },
    addEventListener: (_type: "change", listener: ChangeListener) => {
      listeners.add(listener);
    },
    removeEventListener: (_type: "change", listener: ChangeListener) => {
      listeners.delete(listener);
    },
  }));

  return {
    /** Simulates the user switching the operating system theme. */
    change(next: "light" | "dark") {
      dark = next === "dark";
      const event = { matches: dark } as MediaQueryListEvent;
      listeners.forEach((listener) => listener(event));
    },
    /** Number of live `change` subscriptions, to check for leaks. */
    get listenerCount() {
      return listeners.size;
    },
  };
}
