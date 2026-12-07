/**
 * The round clock: time since the round opened, frozen when it finished.
 *
 * The arithmetic is three pure functions. {@link createRoundClock} is what
 * makes it tick: it recomputes the time from the timestamps of the round and
 * the referee's clock (`serverClock.ts`) whenever one of them changes, and
 * otherwise once per displayed second, on a timer aimed at the next second.
 * Nothing is counted up, so the clock cannot drift, and it does not wait for
 * the stream to move.
 */
import {
  liveStore,
  selectRound,
  type LiveStore,
  type RoundLive,
} from "../../../live/index.ts";
import type { RoundId } from "../../../types/index.ts";
import { serverClock, type ServerClock } from "./serverClock.ts";

/** An ISO timestamp of the stream, in milliseconds since the epoch. */
export function parseTime(iso: string | null): number | null {
  if (iso === null) {
    return null;
  }
  const ms = Date.parse(iso);
  return Number.isNaN(ms) ? null : ms;
}

/**
 * Milliseconds on the round clock: from `openedAt` to `finishedAt`, or to
 * `now` while the round is played. `null` when the round has no start.
 */
export function roundElapsedMs(
  openedAt: number | null,
  finishedAt: number | null,
  now: number,
): number | null {
  if (openedAt === null) {
    return null;
  }
  return Math.max(0, (finishedAt ?? now) - openedAt);
}

/** `mm:ss` for a number of whole seconds; minutes go past 99 if they must. */
export function formatClock(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`;
}

/**
 * When the clock of `round` stopped: its `finished_at`, or the time it
 * entered `finished` when the event did not carry one. `null` while it runs.
 */
export function stoppedAt(round: RoundLive): number | null {
  if (round.finishedAt !== null) {
    return parseTime(round.finishedAt);
  }
  const last = round.phases.at(-1);
  return last?.phase === "finished" ? parseTime(last.at) : null;
}

export type RoundClock = {
  /** For `useSyncExternalStore`: starts the clock with its first listener. */
  subscribe(listener: () => void): () => void;
  /** Whole seconds on the round clock; `null` when there is no round. */
  getSeconds(): number | null;
};

export type RoundClockOptions = {
  store?: LiveStore;
  clock?: ServerClock;
};

/** The clock of round `roundId` of `store`. */
export function createRoundClock(
  roundId: RoundId | null,
  { store = liveStore, clock = serverClock }: RoundClockOptions = {},
): RoundClock {
  const listeners = new Set<() => void>();
  let seconds: number | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stop: (() => void) | undefined;

  /** What the clock depends on in the store, to tell when to recompute. */
  function inputs(round: RoundLive | null): string | null {
    return round === null
      ? null
      : `${round.openedAt}|${round.finishedAt}|${round.phase}`;
  }

  function refresh(): void {
    clearTimeout(timer);
    timer = undefined;
    const round = selectRound(roundId)(store.getState());
    const frozenAt = round === null ? null : stoppedAt(round);
    const elapsed =
      round === null
        ? null
        : roundElapsedMs(parseTime(round.openedAt), frozenAt, clock.now());
    const next = elapsed === null ? null : Math.floor(elapsed / 1000);

    if (elapsed !== null && frozenAt === null && listeners.size > 0) {
      // Aim at the next change of the displayed second.
      timer = setTimeout(refresh, 1000 - (elapsed % 1000));
    }
    if (next !== seconds) {
      seconds = next;
      listeners.forEach((listener) => listener());
    }
  }

  function start(): () => void {
    const leaveStore = store.subscribe((state, previous) => {
      const select = selectRound(roundId);
      if (inputs(select(state)) !== inputs(select(previous))) {
        refresh();
      }
    });
    const leaveClock = clock.subscribe(refresh);
    return () => {
      leaveStore();
      leaveClock();
      clearTimeout(timer);
      timer = undefined;
    };
  }

  refresh();

  return {
    subscribe(listener) {
      listeners.add(listener);
      if (listeners.size === 1) {
        stop = start();
        refresh();
      }
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          stop?.();
          stop = undefined;
        }
      };
    },
    getSeconds: () => seconds,
  };
}
