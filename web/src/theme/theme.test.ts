import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import indexHtml from "../../index.html?raw";
import { fakeSystemTheme } from "../test/systemTheme.ts";
import {
  getTheme,
  initTheme,
  setTheme,
  THEME_STORAGE_KEY,
  toggleTheme,
  useTheme,
} from "./theme.ts";

const root = document.documentElement;
let stopSync: (() => void) | undefined;

function start() {
  stopSync = initTheme();
}

beforeEach(() => {
  window.localStorage.clear();
  root.className = "ca";
});

afterEach(() => {
  stopSync?.();
  stopSync = undefined;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("initTheme", () => {
  it("defaults to the system preference and stores nothing", () => {
    fakeSystemTheme("dark");

    start();

    expect(getTheme()).toBe("dark");
    expect(root).toHaveClass("ca", "dark");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBeNull();
  });

  it("stays light when the system prefers light", () => {
    fakeSystemTheme("light");

    start();

    expect(getTheme()).toBe("light");
    expect(root).not.toHaveClass("dark");
  });

  it("lets a stored choice win over the system preference", () => {
    fakeSystemTheme("dark");
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");

    start();

    expect(getTheme()).toBe("light");
  });

  it("ignores a stored value that is not a theme", () => {
    fakeSystemTheme("dark");
    window.localStorage.setItem(THEME_STORAGE_KEY, "sepia");

    start();

    expect(getTheme()).toBe("dark");
  });

  it("falls back to the system preference when storage is blocked", () => {
    fakeSystemTheme("dark");
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("storage is blocked");
    });

    start();

    expect(getTheme()).toBe("dark");
  });

  it("follows system changes while nothing is stored", () => {
    const system = fakeSystemTheme("light");
    start();

    system.change("dark");
    expect(getTheme()).toBe("dark");

    system.change("light");
    expect(getTheme()).toBe("light");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBeNull();
  });

  it("ignores system changes once a choice is stored", () => {
    const system = fakeSystemTheme("light");
    start();
    setTheme("light");

    system.change("dark");

    expect(getTheme()).toBe("light");
  });

  it("follows a choice made in another tab", () => {
    fakeSystemTheme("light");
    start();

    window.localStorage.setItem(THEME_STORAGE_KEY, "dark");
    window.dispatchEvent(
      new StorageEvent("storage", { key: THEME_STORAGE_KEY }),
    );

    expect(getTheme()).toBe("dark");
  });

  it("stops syncing when its cleanup runs", () => {
    const system = fakeSystemTheme("light");
    const stop = initTheme();

    stop();
    system.change("dark");

    expect(system.listenerCount).toBe(0);
    expect(getTheme()).toBe("light");
  });
});

describe("setTheme", () => {
  it("applies the theme and persists it", () => {
    setTheme("dark");

    expect(getTheme()).toBe("dark");
    expect(root).toHaveClass("ca", "dark");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");
  });

  it("still applies the theme when storage is blocked", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("storage is blocked");
    });

    setTheme("dark");

    expect(getTheme()).toBe("dark");
  });
});

describe("toggleTheme", () => {
  it("flips the theme and persists each choice", () => {
    toggleTheme();
    expect(getTheme()).toBe("dark");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");

    toggleTheme();
    expect(getTheme()).toBe("light");
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
  });
});

describe("useTheme", () => {
  it("re-renders with the new theme when it is set", () => {
    const { result } = renderHook(() => useTheme());
    expect(result.current.theme).toBe("light");

    act(() => result.current.setTheme("dark"));
    expect(result.current.theme).toBe("dark");

    act(() => result.current.toggleTheme());
    expect(result.current.theme).toBe("light");
  });

  it("re-renders when the system preference changes", () => {
    const system = fakeSystemTheme("light");
    start();
    const { result } = renderHook(() => useTheme());

    act(() => system.change("dark"));

    expect(result.current.theme).toBe("dark");
  });
});

// The script inlined in index.html applies the theme before the bundle loads.
// It cannot import this module, so run it here and compare with initTheme().
describe("index.html theme script", () => {
  const page = new DOMParser().parseFromString(indexHtml, "text/html");
  const script = page.querySelector("head script:not([src])")?.textContent;

  function runInlineScript(): string {
    if (!script) {
      throw new Error("index.html has no inline theme script");
    }
    root.className = page.documentElement.className;
    new Function(script)();
    return root.className;
  }

  it("puts the tokens root class on <html>", () => {
    expect(page.documentElement.className).toBe("ca");
  });

  it.each([
    { system: "light", stored: null },
    { system: "dark", stored: null },
    { system: "dark", stored: "light" },
    { system: "light", stored: "dark" },
    { system: "dark", stored: "sepia" },
  ] as const)(
    "resolves the same theme as initTheme (system $system, stored $stored)",
    ({ system, stored }) => {
      fakeSystemTheme(system);
      if (stored !== null) {
        window.localStorage.setItem(THEME_STORAGE_KEY, stored);
      }

      const fromScript = runInlineScript();
      root.className = "ca";
      start();

      expect(fromScript).toBe(root.className);
    },
  );

  it("survives blocked storage", () => {
    fakeSystemTheme("dark");
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("storage is blocked");
    });

    expect(runInlineScript()).toBe("ca dark");
  });
});
