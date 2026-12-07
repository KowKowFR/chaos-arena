import { messages } from "../../../i18n/index.ts";
import type { RoundId } from "../../../types/index.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { formatClock } from "../clock/roundClock.ts";
import { useRoundClock } from "../clock/useRoundClock.ts";
import styles from "./RoundClock.module.css";

const t = messages.live.clock;

interface RoundClockProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
  /**
   * The longest the round can last, in milliseconds, for "of 10:00". Neither
   * the stream nor the API gives it yet (it is the sum of the four timeouts
   * of the referee's round configuration, ten minutes by default), so the
   * screen passes nothing and the caption reads "elapsed": a limit that the
   * referee may not apply is not shown.
   */
  limitMs?: number | null;
}

/**
 * The large round clock (design/DESIGN.md §6.4, item 1): time since the
 * round opened, frozen when it is finished. It renders once per second.
 */
export function RoundClock({ roundId, limitMs = null }: RoundClockProps) {
  const seconds = useRoundClock(roundId);

  return (
    <div className={styles.clock} role="timer" aria-label={t.label}>
      <div className={`tabular-nums ${styles.time}`}>
        {seconds === null ? (
          <>
            <span aria-hidden="true">{t.empty}</span>
            <VisuallyHidden>{t.notStarted}</VisuallyHidden>
          </>
        ) : (
          formatClock(seconds)
        )}
      </div>
      <div className={styles.caption} aria-hidden={seconds === null}>
        {limitMs === null
          ? t.elapsed
          : t.limit(formatClock(Math.floor(limitMs / 1000)))}
      </div>
    </div>
  );
}
