import { useEffect, useState } from "react";
import { easeOutCubic } from "../../motion/useCountUp.ts";

/** Length of the count-up (design/DESIGN.md §5: about one second). */
export const ENTRANCE_MS = 1_000;

interface EntranceOptions {
  /** False pauses the count where it is (off-screen, hidden tab). */
  running: boolean;
  /** True ends it at once (reduced motion). */
  instant: boolean;
}

/**
 * The count-up of the screen (design/DESIGN.md §5): a progress that eases
 * from 0 to 1 over {@link ENTRANCE_MS} with a cubic ease-out, and starts
 * over from 0 when `subject` changes. Every figure, the stack of the chart,
 * the donut, the ring and the bars are their final value times this
 * progress, so they grow together, as in the mockup.
 *
 * `useCountUp` starts over when its target changes, which would send the
 * counters back to zero with every call the stream adds: here the target
 * is free to move, only a new subject (another period, round, tournament
 * or month) restarts the count. One frame is requested per step until the
 * end, none while paused or after unmount.
 */
export function useEntrance(
  subject: string,
  { running, instant }: EntranceOptions,
): number {
  const [progress, setProgress] = useState({ subject, elapsedMs: 0 });
  if (progress.subject !== subject) {
    // A new subject: count again from zero.
    setProgress({ subject, elapsedMs: 0 });
  }
  const elapsedMs = progress.subject === subject ? progress.elapsedMs : 0;
  const complete = instant || elapsedMs >= ENTRANCE_MS;

  useEffect(() => {
    if (complete || !running) {
      return;
    }
    let previous: number | null = null;
    let frame = window.requestAnimationFrame(function step(now) {
      const delta = previous === null ? 0 : now - previous;
      previous = now;
      if (delta > 0) {
        setProgress((current) =>
          current.subject === subject
            ? { subject, elapsedMs: current.elapsedMs + delta }
            : current,
        );
      }
      frame = window.requestAnimationFrame(step);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [complete, running, subject]);

  return complete ? 1 : easeOutCubic(elapsedMs / ENTRANCE_MS);
}
