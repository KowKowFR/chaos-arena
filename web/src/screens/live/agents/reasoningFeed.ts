/**
 * Makes the reasoning of one side tick (`reasoning.ts`): follows its text in
 * the current round of the live store and types it, {@link TICK_MS} apart.
 *
 * The store can change ten times per second and so can the cursor. Text is
 * folded in and typed in the same tick, so whoever listens is told at most
 * once per tick (design/DESIGN.md §5: live UI state at 10 Hz maximum), and
 * not at all while nothing is being typed: the timer only exists while text
 * is pending and something listens.
 *
 * The text is read through `selectShownText` (`secrecy.ts`): while Red's
 * round is played the feed of Red holds nothing of its text, so it types
 * nothing and tells nobody.
 */
import { useEffect, useMemo, useSyncExternalStore } from "react";
import {
  liveStore,
  selectCurrentRoundId,
  type LiveStore,
} from "../../../live/index.ts";
import type { RoundId, Side } from "../../../types/index.ts";
import {
  TICK_MS,
  receive,
  revealAll,
  start,
  tick,
  type Reasoning,
} from "./reasoning.ts";
import { selectReasoningSealed, selectShownText } from "./secrecy.ts";

export type ReasoningFeed = {
  /** Calls `listener` when the reasoning changed. Returns the unsubscribe. */
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => Reasoning;
  /**
   * `true` shows what is received at once instead of typing it: reduced
   * motion, or a terminal nobody can see.
   */
  setInstant: (instant: boolean) => void;
};

/**
 * The reasoning of `side` in the current round of `store`.
 *
 * What the store holds when the feed starts following it is shown as it is:
 * it was written before the spectator arrived. What arrives afterwards is
 * typed, and so is a new round from its first character, even when its
 * first text came in the same batch as its opening.
 *
 * Red's reasoning, sealed while its round is played, is shown whole and at
 * once when the round is finished: it was written over the round, typing it
 * then would replay it.
 */
export function createReasoningFeed(
  side: Side,
  store: LiveStore = liveStore,
): ReasoningFeed {
  const read = (): {
    roundId: RoundId | null;
    sealed: boolean;
    text: string;
  } => {
    const live = store.getState();
    const roundId = selectCurrentRoundId(live);
    return {
      roundId,
      sealed: selectReasoningSealed(roundId, side)(live),
      text: selectShownText(roundId, side)(live),
    };
  };
  const listeners = new Set<() => void>();
  const initial = read();
  let roundId = initial.roundId;
  let sealed = initial.sealed;
  let state = start(initial.text);
  let instant = false;
  let timer: number | undefined;
  let stopFollowing: (() => void) | undefined;

  const stopTyping = () => {
    window.clearInterval(timer);
    timer = undefined;
  };

  const update = (next: Reasoning) => {
    if (next !== state) {
      state = next;
      listeners.forEach((notify) => notify());
    }
  };

  const onTick = () => {
    const next = tick(receive(state, read().text));
    if (next.pending === 0) {
      stopTyping();
    }
    update(next);
  };

  const onStoreChange = () => {
    const now = read();
    if (now.roundId !== roundId) {
      // Another round: its reasoning replaces the previous one at once, and
      // is typed from its start.
      roundId = now.roundId;
      sealed = now.sealed;
      stopTyping();
      update(receive(start(""), now.text));
    } else if (now.sealed !== sealed) {
      // The round is over: the reasoning sealed until now is shown whole,
      // at once.
      sealed = now.sealed;
      stopTyping();
      update(start(now.text));
    }
    if (instant) {
      update(revealAll(receive(state, now.text)));
    } else if (now.text !== state.source || state.pending > 0) {
      // Folded and typed by the next tick, in one update.
      timer ??= window.setInterval(onTick, TICK_MS);
    }
  };

  return {
    subscribe(listener) {
      listeners.add(listener);
      if (stopFollowing === undefined) {
        // What arrived while nobody listened is not typed after the fact.
        const now = read();
        state =
          now.roundId === roundId
            ? revealAll(receive(state, now.text))
            : start(now.text);
        roundId = now.roundId;
        sealed = now.sealed;
        stopFollowing = store.subscribe(onStoreChange);
      }
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          stopFollowing?.();
          stopFollowing = undefined;
          stopTyping();
        }
      };
    },
    getSnapshot: () => state,
    setInstant(next) {
      instant = next;
      if (instant) {
        stopTyping();
        update(revealAll(receive(state, read().text)));
      }
    },
  };
}

/**
 * The reasoning of `side` in the current round, typed as it arrives. The
 * component re-renders at most once per tick, and not at all while the side
 * writes nothing.
 */
export function useReasoning(side: Side, instant: boolean): Reasoning {
  const feed = useMemo(() => createReasoningFeed(side), [side]);
  useEffect(() => feed.setInstant(instant), [feed, instant]);
  return useSyncExternalStore(feed.subscribe, feed.getSnapshot);
}
