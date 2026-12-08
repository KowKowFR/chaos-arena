/**
 * The player of a replay as pure functions: which step is on screen and
 * whether the replay plays (design/reference/05-replay.dc.html, its `play`,
 * `prev` and `next`). `useReplayPlayer.ts` runs it.
 *
 * The step on screen is kept by its key (`steps.ts`), not by its position:
 * when a refresh of a running round adds steps, Red's among them once the
 * round is over, the same step stays on screen wherever it moved.
 */

/** Time between two steps while the replay plays (design/DESIGN.md §6.6). */
export const PLAY_INTERVAL_MS = 1800;

/**
 * Query parameter of the step on screen, counted from 1 as the screen
 * counts them: `/replay/<round id>?step=4` opens the fourth step.
 */
export const STEP_PARAM = "step";

export type PlayerState = {
  /** Key of the step on screen; `null` while the log has no step. */
  key: string | null;
  /** Its position when it was chosen, used if the key is gone. */
  index: number;
  playing: boolean;
};

/** `index` within the steps of a log of `count` steps. */
function clamp(index: number, count: number): number {
  return Math.min(Math.max(index, 0), Math.max(count - 1, 0));
}

/** The step number of a `?step=` value: a whole number from 1, or `null`. */
export function parseStepParam(value: string | null): number | null {
  return value !== null && /^[1-9]\d{0,5}$/.test(value) ? Number(value) : null;
}

/**
 * The player when the screen opens: paused, on step `position` (from 1),
 * the last one if there are fewer, the first one without a position.
 */
export function startAt(
  keys: readonly string[],
  position: number | null,
): PlayerState {
  const index = clamp(position === null ? 0 : position - 1, keys.length);
  return { key: keys[index] ?? null, index, playing: false };
}

/**
 * The index of the step on screen in `keys`: where its key is now, or the
 * position it had, within the steps there are.
 */
export function currentIndex(
  state: PlayerState,
  keys: readonly string[],
): number {
  const found = state.key === null ? -1 : keys.indexOf(state.key);
  return found === -1 ? clamp(state.index, keys.length) : found;
}

/** Step `index` on screen, within the steps there are. */
export function selectStep(
  state: PlayerState,
  keys: readonly string[],
  index: number,
): PlayerState {
  const next = clamp(index, keys.length);
  return { ...state, key: keys[next] ?? null, index: next };
}

/** Play or pause. Playing from the last step starts over from the first. */
export function togglePlay(
  state: PlayerState,
  keys: readonly string[],
): PlayerState {
  if (state.playing) {
    return { ...state, playing: false };
  }
  if (keys.length === 0) {
    return state;
  }
  const atEnd = currentIndex(state, keys) >= keys.length - 1;
  return { ...(atEnd ? selectStep(state, keys, 0) : state), playing: true };
}

/** One beat of the replay: the next step; it stops on the last one. */
export function tick(state: PlayerState, keys: readonly string[]): PlayerState {
  const last = keys.length - 1;
  const index = currentIndex(state, keys);
  if (index >= last) {
    return { ...state, playing: false };
  }
  const next = selectStep(state, keys, index + 1);
  return next.index >= last ? { ...next, playing: false } : next;
}

/**
 * The step a key leads to from step `index` of `count`, or `null` for a
 * key the player does not use: ← and → move by one, Home and End go to the
 * first and the last step.
 */
export function stepForKey(
  key: string,
  index: number,
  count: number,
): number | null {
  switch (key) {
    case "ArrowLeft":
      return clamp(index - 1, count);
    case "ArrowRight":
      return clamp(index + 1, count);
    case "Home":
      return 0;
    case "End":
      return clamp(count - 1, count);
    default:
      return null;
  }
}
