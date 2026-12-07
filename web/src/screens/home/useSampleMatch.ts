import { createContext, useContext, useMemo } from "react";
import { type Clock, createClock, useClock } from "../../motion/clock.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import {
  type MatchFrame,
  SAMPLE_FINAL_TICK,
  SAMPLE_TICK_MS,
  sampleMatchFrame,
} from "./sampleData.ts";

/** A clock for the sample round. One per Home page (see HomePage.tsx). */
export function createSampleMatchClock(): Clock {
  return createClock(SAMPLE_TICK_MS);
}

/** The clock the blocks of one Home page share, so their scores agree. */
export const SampleMatchClockContext = createContext<Clock | null>(null);

/**
 * The match the Home page shows, right now. SAMPLE DATA: a scripted round
 * that loops (see sampleData.ts), not the referee's.
 *
 * The round advances only while a block that shows it is `running` (on
 * screen, tab visible). Under reduced motion it does not move: the block
 * shows the finished round.
 */
export function useSampleMatch(running: boolean): MatchFrame {
  const clock = useContext(SampleMatchClockContext);
  if (!clock) {
    throw new Error("useSampleMatch needs a SampleMatchClockContext");
  }
  const reducedMotion = usePrefersReducedMotion();
  const tick = useClock(clock, running && !reducedMotion);

  return useMemo(
    () => sampleMatchFrame(reducedMotion ? SAMPLE_FINAL_TICK : tick),
    [reducedMotion, tick],
  );
}
