import { useMemo, useSyncExternalStore } from "react";
import type { RoundId } from "../../../types/index.ts";
import { createRoundClock } from "./roundClock.ts";

/**
 * Whole seconds on the clock of round `roundId`: the time since it opened,
 * frozen once it is finished, `null` when there is no such round.
 *
 * The component re-renders when the displayed second changes and at no other
 * time, whatever the rate of the stream. Format the value with `formatClock`.
 */
export function useRoundClock(roundId: RoundId | null): number | null {
  const clock = useMemo(() => createRoundClock(roundId), [roundId]);
  return useSyncExternalStore(clock.subscribe, clock.getSeconds);
}
