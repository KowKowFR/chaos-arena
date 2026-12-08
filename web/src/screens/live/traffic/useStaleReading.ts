import { useEffect, useState } from "react";
import { STALE_AFTER_MS } from "./trafficText.ts";

/**
 * Whether the reading with sequence number `seq` is stale: `STALE_AFTER_MS`
 * went by in this browser without a newer one replacing it. That covers a
 * lost stream as well as a referee that stopped sampling, without reading
 * the state of the connection, which the sample round does not use.
 *
 * `null` (no reading) is never stale. The time runs from when the component
 * first sees the reading: one timer per reading, no tick.
 */
export function useStaleReading(seq: number | null): boolean {
  const [staleSeq, setStaleSeq] = useState<number | null>(null);

  useEffect(() => {
    if (seq === null) {
      return;
    }
    const timer = setTimeout(() => setStaleSeq(seq), STALE_AFTER_MS);
    return () => clearTimeout(timer);
  }, [seq]);

  return seq !== null && staleSeq === seq;
}
