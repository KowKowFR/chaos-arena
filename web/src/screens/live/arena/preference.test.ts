import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ARENA_STORAGE_KEY,
  readArenaShown,
  storeArenaShown,
  useArenaShown,
} from "./preference.ts";

afterEach(() => {
  vi.restoreAllMocks();
  window.localStorage.clear();
});

/** Makes every access to localStorage throw, as a browser that blocks it. */
function blockStorage() {
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("SecurityError");
  });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("SecurityError");
  });
}

describe("readArenaShown and storeArenaShown", () => {
  it("shows the arena until the user hides it", () => {
    expect(readArenaShown()).toBe(true);

    storeArenaShown(false);
    expect(window.localStorage.getItem(ARENA_STORAGE_KEY)).toBe("hidden");
    expect(readArenaShown()).toBe(false);

    storeArenaShown(true);
    expect(window.localStorage.getItem(ARENA_STORAGE_KEY)).toBe("shown");
    expect(readArenaShown()).toBe(true);
  });

  it("shows it when the stored value means nothing", () => {
    window.localStorage.setItem(ARENA_STORAGE_KEY, "maybe");
    expect(readArenaShown()).toBe(true);
  });

  it("shows it, and does not throw, when the browser blocks storage", () => {
    blockStorage();

    expect(readArenaShown()).toBe(true);
    expect(() => storeArenaShown(false)).not.toThrow();
  });
});

describe("useArenaShown", () => {
  it("starts from the stored choice and stores each change", () => {
    window.localStorage.setItem(ARENA_STORAGE_KEY, "hidden");
    const { result } = renderHook(() => useArenaShown());
    expect(result.current[0]).toBe(false);

    act(() => result.current[1](true));

    expect(result.current[0]).toBe(true);
    expect(window.localStorage.getItem(ARENA_STORAGE_KEY)).toBe("shown");
  });

  it("still toggles for the page when storage is blocked", () => {
    blockStorage();
    const { result } = renderHook(() => useArenaShown());

    act(() => result.current[1](false));

    expect(result.current[0]).toBe(false);
  });
});
