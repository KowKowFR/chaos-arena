import { useEffect, useState } from "react";

export interface CountUpOptions {
  /** Length of the animation in ms (design: about one second). */
  durationMs?: number;
  /** False pauses the count where it is (off-screen, hidden tab). */
  running?: boolean;
  /** True shows the target at once (reduced motion). */
  instant?: boolean;
}

/** Cubic ease-out: fast start, slow landing. `progress` goes from 0 to 1. */
export function easeOutCubic(progress: number): number {
  return 1 - (1 - progress) ** 3;
}

/**
 * Count-up animation (design/DESIGN.md §5): the returned value eases from 0
 * to `target` over `durationMs`, one step per animation frame, and starts
 * over from 0 when `target` changes. The value is not rounded. No frame is
 * requested once the target is reached, while paused or after unmount.
 */
export function useCountUp(
  target: number,
  { durationMs = 1000, running = true, instant = false }: CountUpOptions = {},
): number {
  const [progress, setProgress] = useState({ target, elapsedMs: 0 });
  if (progress.target !== target) {
    // A new target: count again from zero.
    setProgress({ target, elapsedMs: 0 });
  }
  const elapsedMs = progress.target === target ? progress.elapsedMs : 0;
  const complete = instant || elapsedMs >= durationMs;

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
          current.target === target
            ? { target, elapsedMs: current.elapsedMs + delta }
            : current,
        );
      }
      frame = window.requestAnimationFrame(step);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [complete, running, target]);

  return complete ? target : target * easeOutCubic(elapsedMs / durationMs);
}
