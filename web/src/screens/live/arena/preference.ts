/**
 * Whether the arena is shown, as the user last chose in this browser. The
 * scene is shown until the user hides it.
 */
import { useCallback, useState } from "react";

/** localStorage key of the choice: `"hidden"` or `"shown"`. */
export const ARENA_STORAGE_KEY = "chaos-arena:live-arena";

/** The stored choice; shown when nothing is stored or storage is blocked. */
export function readArenaShown(): boolean {
  try {
    return window.localStorage.getItem(ARENA_STORAGE_KEY) !== "hidden";
  } catch {
    // Storage can be blocked by the browser: the default applies.
    return true;
  }
}

/** Remembers the choice across visits. */
export function storeArenaShown(shown: boolean): void {
  try {
    window.localStorage.setItem(ARENA_STORAGE_KEY, shown ? "shown" : "hidden");
  } catch {
    // Storage can be blocked by the browser: the choice lasts for this page.
  }
}

/** Whether the arena is shown, and the function that changes and stores it. */
export function useArenaShown(): [boolean, (shown: boolean) => void] {
  const [shown, setShown] = useState(readArenaShown);
  const change = useCallback((next: boolean) => {
    setShown(next);
    storeArenaShown(next);
  }, []);
  return [shown, change];
}
