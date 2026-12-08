/**
 * Whether a side is writing right now: its reasoning in the current round
 * grew less than {@link WRITING_QUIET_MS} ago. The stream says what was
 * written, not that the side stopped, so silence is what ends it.
 */
import { useMemo, useSyncExternalStore } from "react";
import {
  liveStore,
  selectAgentText,
  selectCurrentRoundId,
  type LiveStore,
} from "../../../live/index.ts";
import type { Side } from "../../../types/index.ts";

/** Silence after which a side is no longer considered to be writing. */
export const WRITING_QUIET_MS = 1500;

export type WritingSignal = {
  /** Calls `listener` when the answer changes. Returns the unsubscribe. */
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => boolean;
};

/**
 * Follows the text of `side` in the current round of `store` while
 * something listens. Text that was there when it started listening does not
 * count as writing; the text a new round opens with does.
 */
export function createWritingSignal(
  side: Side,
  store: LiveStore = liveStore,
): WritingSignal {
  const read = () => {
    const live = store.getState();
    const roundId = selectCurrentRoundId(live);
    return { roundId, text: selectAgentText(roundId, side)(live) };
  };
  const listeners = new Set<() => void>();
  let writing = false;
  let quiet: number | undefined;
  let stopFollowing: (() => void) | undefined;

  const set = (next: boolean) => {
    if (next !== writing) {
      writing = next;
      listeners.forEach((notify) => notify());
    }
  };

  const wrote = () => {
    window.clearTimeout(quiet);
    quiet = window.setTimeout(() => set(false), WRITING_QUIET_MS);
    set(true);
  };

  return {
    subscribe(listener) {
      listeners.add(listener);
      if (stopFollowing === undefined) {
        let seen = read();
        stopFollowing = store.subscribe(() => {
          const now = read();
          if (now.roundId === seen.roundId && now.text === seen.text) {
            return;
          }
          const newRound = now.roundId !== seen.roundId;
          seen = now;
          if (!newRound || now.text !== "") {
            wrote();
          } else {
            window.clearTimeout(quiet);
            set(false);
          }
        });
      }
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          stopFollowing?.();
          stopFollowing = undefined;
          window.clearTimeout(quiet);
          writing = false;
        }
      };
    },
    getSnapshot: () => writing,
  };
}

/**
 * Whether `side` is writing in the current round. The component re-renders
 * when the answer changes, not on every piece of text.
 */
export function useIsWriting(side: Side): boolean {
  const signal = useMemo(() => createWritingSignal(side), [side]);
  return useSyncExternalStore(signal.subscribe, signal.getSnapshot);
}
