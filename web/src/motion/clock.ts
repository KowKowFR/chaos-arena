import { useSyncExternalStore } from "react";

/** A tick counter several blocks can follow together. */
export interface Clock {
  /** Ticks counted so far. */
  getTicks: () => number;
  /** Calls `listener` at every tick. Returns the function that unsubscribes. */
  subscribe: (listener: () => void) => () => void;
}

/**
 * A clock that ticks every `periodMs` while something listens to it, and
 * only then: the timer starts with the first listener and stops with the
 * last one, keeping its count. Blocks that read the same clock stay in step
 * with each other, whichever of them is on screen.
 */
export function createClock(periodMs: number): Clock {
  let ticks = 0;
  let timer: number | undefined;
  const listeners = new Set<() => void>();

  return {
    getTicks: () => ticks,
    subscribe(listener) {
      listeners.add(listener);
      timer ??= window.setInterval(() => {
        ticks += 1;
        listeners.forEach((notify) => notify());
      }, periodMs);

      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          window.clearInterval(timer);
          timer = undefined;
        }
      };
    },
  };
}

const noSubscription = () => () => {};

/**
 * The tick count of `clock`. The component follows the clock while
 * `running` is true; when false it stops listening, so a clock nobody
 * listens to stops.
 */
export function useClock(clock: Clock, running = true): number {
  return useSyncExternalStore(
    running ? clock.subscribe : noSubscription,
    clock.getTicks,
    clock.getTicks,
  );
}
