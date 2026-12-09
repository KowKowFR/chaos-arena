/**
 * Whether a side did something a moment ago: anything of the side reached
 * the store in the current round less than {@link ACTIVE_MS} ago. Text, a
 * model call, a tool call or its result, and for Red its attack.
 *
 * Only that something happened is told, never what: Red's text and attack
 * are secret until the round is over (agents/secrecy.ts). The store gives
 * each side a new object whenever anything of the side changes, so the
 * signal compares identities and never reads what the side wrote.
 */
import { useMemo, useSyncExternalStore } from "react";
import {
  liveStore,
  selectAgent,
  selectAttackedAt,
  selectCurrentRoundId,
  type AgentLive,
  type LiveStore,
} from "../../../live/index.ts";
import type { RoundId, Side } from "../../../types/index.ts";

/**
 * How long a side counts as active after its latest event. Longer than the
 * pause between two calls of an agent that is working, shorter than the
 * pause of one that waits.
 */
export const ACTIVE_MS = 2500;

export type ActivitySignal = {
  /** Calls `listener` when the answer changes. Returns the unsubscribe. */
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => boolean;
};

type Seen = {
  roundId: RoundId | null;
  agent: AgentLive | null;
  attackedAt: string | null;
};

function hasActivity({ agent, attackedAt }: Seen): boolean {
  return (
    attackedAt !== null ||
    (agent !== null &&
      (agent.text !== "" || agent.usage.calls > 0 || agent.tools.length > 0))
  );
}

/**
 * Follows `side` in the current round of `store` while something listens.
 * What was there when it started listening does not count; what a new round
 * opens with does.
 */
export function createActivitySignal(
  side: Side,
  store: LiveStore = liveStore,
): ActivitySignal {
  const read = (): Seen => {
    const live = store.getState();
    const roundId = selectCurrentRoundId(live);
    return {
      roundId,
      agent: selectAgent(roundId, side)(live),
      attackedAt: side === "red" ? selectAttackedAt(roundId)(live) : null,
    };
  };
  const listeners = new Set<() => void>();
  let active = false;
  let quiet: number | undefined;
  let stopFollowing: (() => void) | undefined;

  const set = (next: boolean) => {
    if (next !== active) {
      active = next;
      listeners.forEach((notify) => notify());
    }
  };

  const acted = () => {
    window.clearTimeout(quiet);
    quiet = window.setTimeout(() => set(false), ACTIVE_MS);
    set(true);
  };

  return {
    subscribe(listener) {
      listeners.add(listener);
      if (stopFollowing === undefined) {
        let seen = read();
        stopFollowing = store.subscribe(() => {
          const now = read();
          if (
            now.roundId === seen.roundId &&
            now.agent === seen.agent &&
            now.attackedAt === seen.attackedAt
          ) {
            return;
          }
          const newRound = now.roundId !== seen.roundId;
          seen = now;
          if (!newRound || hasActivity(now)) {
            acted();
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
          active = false;
        }
      };
    },
    getSnapshot: () => active,
  };
}

/**
 * Whether `side` did something a moment ago in the current round. The
 * component re-renders when the answer changes, not on every event.
 */
export function useIsActive(side: Side): boolean {
  const signal = useMemo(() => createActivitySignal(side), [side]);
  return useSyncExternalStore(signal.subscribe, signal.getSnapshot);
}
