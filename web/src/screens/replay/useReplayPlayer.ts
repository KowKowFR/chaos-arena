import { useEffect, useState } from "react";
import { useSearchParams } from "react-router";
import { usePageVisible } from "../../motion/useMotionGate.ts";
import {
  PLAY_INTERVAL_MS,
  STEP_PARAM,
  currentIndex,
  parseStepParam,
  selectStep,
  startAt,
  tick,
  togglePlay,
} from "./player.ts";

/**
 * Wait before the URL follows the step on screen: going through the steps
 * quickly rewrites it once, at the end, and browsers limit how often a page
 * may rewrite its URL.
 */
export const URL_DELAY_MS = 400;

export type ReplayPlayer = {
  /** Index of the step on screen; 0 while the log has no step. */
  index: number;
  playing: boolean;
  /**
   * What the live region of the player says: the step the reader moved to,
   * once. Empty when the replay itself moved on, so that playing does not
   * speak every 1.8 s.
   */
  announcement: string;
  /**
   * Puts step `index` on screen. `announce: false` when the focus moves to
   * the step, which says it already.
   */
  select(index: number, options?: { announce?: boolean }): void;
  togglePlay(): void;
};

/**
 * Runs the player of `player.ts` over the steps whose keys are `keys`:
 *
 * - It opens on the step of the URL (`?step=4`) and keeps the URL on the
 *   step on screen, without adding to the history.
 * - While it plays, the next step comes every {@link PLAY_INTERVAL_MS}, and
 *   it stops on the last one. A hidden tab holds it where it is; it goes on
 *   when the tab is back. A step chosen meanwhile restarts the wait.
 * - `describe(index)` is what the live region says when the reader moves to
 *   step `index`.
 *
 * Under reduced motion it plays all the same: only its transitions stop,
 * which design/tokens.css takes care of.
 */
export function useReplayPlayer(
  keys: readonly string[],
  describe: (index: number) => string,
): ReplayPlayer {
  const [params, setParams] = useSearchParams();
  const urlPosition = parseStepParam(params.get(STEP_PARAM));
  const [state, setState] = useState(() => startAt(keys, urlPosition));
  const [announcement, setAnnouncement] = useState("");
  const pageVisible = usePageVisible();
  const index = currentIndex(state, keys);
  const position = keys.length === 0 ? null : index + 1;

  useEffect(() => {
    if (!state.playing || !pageVisible) {
      return;
    }
    const timer = window.setTimeout(() => {
      setState((current) => tick(current, keys));
      setAnnouncement("");
    }, PLAY_INTERVAL_MS);
    return () => window.clearTimeout(timer);
    // `index`: a step chosen while playing restarts the wait.
  }, [state.playing, pageVisible, index, keys]);

  useEffect(() => {
    if (position === null || position === (urlPosition ?? 1)) {
      return;
    }
    const timer = window.setTimeout(() => {
      setParams(
        (current) => {
          const next = new URLSearchParams(current);
          next.set(STEP_PARAM, String(position));
          return next;
        },
        { replace: true, preventScrollReset: true },
      );
    }, URL_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [position, urlPosition, setParams]);

  return {
    index,
    playing: state.playing,
    announcement,
    select(target, { announce = true } = {}) {
      const next = selectStep(state, keys, target).index;
      if (keys.length === 0 || next === index) {
        return;
      }
      setState((current) => selectStep(current, keys, next));
      setAnnouncement(announce ? describe(next) : "");
    },
    togglePlay() {
      setState((current) => togglePlay(current, keys));
    },
  };
}
