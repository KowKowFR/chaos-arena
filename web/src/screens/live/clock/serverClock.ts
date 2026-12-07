/**
 * The referee's clock, as this browser can know it.
 *
 * Every time of a round (`opened_at`, the phase changes, `finished_at`) is
 * read on the referee's clock. The browser's own clock may be seconds or
 * minutes away from it, so "now" is not `Date.now()`: it is estimated from the
 * stream. Each event says what time it was on the referee when it happened;
 * the newest one, paired with the local instant at which it was received, is
 * an anchor, and the referee's clock is that anchor plus the local time that
 * went by since. Local time is read on the monotonic clock, which a change
 * of the system clock does not move.
 *
 * An event is always received some time after it happened (the network, the
 * 100 ms batching, or minutes when a round is replayed on connection), so an
 * anchor can only place the referee's clock too early, never too late. The
 * anchor kept is therefore the one that places it the latest: the estimate
 * settles on the event that travelled the fastest, and a burst of old events
 * never pulls it back.
 *
 * The other side of that rule: the estimate is only ever corrected forward.
 * If the referee's clock is set back while the page is open, the estimate
 * stays ahead until the store is emptied or the page reloaded.
 */
import { liveStore, type LiveStore } from "../../../live/index.ts";

/** The referee's clock read `serverMs` when the local clock read `localMs`. */
export type ClockAnchor = { serverMs: number; localMs: number };

/** Of two anchors, the one that places the referee's clock the latest. */
export function fresherAnchor(
  current: ClockAnchor | null,
  candidate: ClockAnchor,
): ClockAnchor {
  if (current === null) {
    return candidate;
  }
  const lead = (anchor: ClockAnchor) => anchor.serverMs - anchor.localMs;
  return lead(candidate) > lead(current) ? candidate : current;
}

export type ServerClock = {
  /** The time on the referee's clock, in milliseconds since the epoch. */
  now(): number;
  /** Calls `listener` when the estimate is corrected. Returns the way out. */
  subscribe(listener: () => void): () => void;
};

/**
 * Follows `store` and keeps the best anchor its events gave. `localNow` is
 * the monotonic clock, in milliseconds.
 */
export function createServerClock(
  store: LiveStore,
  localNow: () => number = () => performance.now(),
): ServerClock {
  let anchor: ClockAnchor | null = null;
  /** The newest event time the anchor was last compared with. */
  let observed: number | null = null;
  const listeners = new Set<() => void>();

  function observe(newest: number | null): void {
    if (newest === observed) {
      return;
    }
    // The newest time going back means the store was emptied: what the
    // previous history said about the clock is not carried over.
    const restarted = observed !== null && (newest ?? 0) < observed;
    observed = newest;
    const previous = anchor;
    if (newest === null) {
      anchor = null;
    } else {
      const candidate = { serverMs: newest, localMs: localNow() };
      anchor = restarted ? candidate : fresherAnchor(anchor, candidate);
    }
    if (anchor !== previous) {
      listeners.forEach((listener) => listener());
    }
  }

  observe(store.getState().newestAt);
  store.subscribe((state) => observe(state.newestAt));

  return {
    now() {
      // Before the first event there is nothing to estimate from, and no
      // round to time either.
      return anchor === null
        ? Date.now()
        : anchor.serverMs + (localNow() - anchor.localMs);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** The clock of the referee behind `useLive`. */
export const serverClock: ServerClock = createServerClock(liveStore);
