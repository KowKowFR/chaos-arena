import { useEffect, useState } from "react";

/**
 * Counts the `periodMs` intervals elapsed while `running` is true. Pausing
 * keeps the count, so the animation resumes where it stopped. No timer
 * exists while paused or after unmount.
 */
export function useTicker(periodMs: number, running = true): number {
  const [ticks, setTicks] = useState(0);

  useEffect(() => {
    if (!running) {
      return;
    }
    const timer = window.setInterval(() => {
      setTicks((count) => count + 1);
    }, periodMs);
    return () => window.clearInterval(timer);
  }, [periodMs, running]);

  return ticks;
}

/**
 * Index cycling through `count` items, moving on every `periodMs` while
 * `running` (design/DESIGN.md §5: rotating verb, round steps, verdicts).
 * Starts at 0. Under reduced motion, keep `running` false and show the
 * resting state of the block instead.
 */
export function useCycle(
  count: number,
  periodMs: number,
  running = true,
): number {
  const ticks = useTicker(periodMs, running);
  return count > 0 ? ticks % count : 0;
}
