import { useEffect } from "react";
import { liveStore } from "../../../live/index.ts";
import { playSampleMatch } from "./playSampleMatch.ts";

/** Plays the sample match in the live store while `enabled`. */
export function useSampleMatch(enabled: boolean): void {
  useEffect(() => {
    if (enabled) {
      return playSampleMatch(liveStore);
    }
  }, [enabled]);
}
