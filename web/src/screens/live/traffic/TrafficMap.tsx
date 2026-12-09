import { useId, useMemo } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAttackedAt,
  selectCurrentRoundId,
  selectPhases,
  selectRevealedAttack,
  selectSlo,
  useLive,
} from "../../../live/index.ts";
import { useMotionGate } from "../../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../../motion/usePrefersReducedMotion.ts";
import { Badge } from "../../../ui/Badge.tsx";
import { Card } from "../../../ui/Card.tsx";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { faultsOf } from "../../../types/index.ts";
import { ServiceCards } from "./ServiceCards.tsx";
import { TrafficDiagram } from "./TrafficDiagram.tsx";
import styles from "./TrafficMap.module.css";
import { calmEnd, trafficState, type ErrorReading } from "./trafficState.ts";
import {
  STALE_AFTER_MS,
  announceTraffic,
  describeTraffic,
  formatPercent,
  trafficNote,
} from "./trafficText.ts";
import { useStaleReading } from "./useStaleReading.ts";

const t = messages.live.traffic;

const STALE_SECONDS = STALE_AFTER_MS / 1000;

/**
 * The error rate of the gateway, where the mockup shows a request rate the
 * stream does not carry.
 */
function ErrorRate({ reading }: { reading: ErrorReading }) {
  const high = reading.status === "high";
  const value =
    reading.value === null ? t.noValue : formatPercent(reading.value);

  return (
    <span
      className={classNames(styles.readout, high && styles.readoutHigh)}
      data-errors={reading.status}
    >
      {high ? t.errors.high(value) : t.errors.readout(value)}
    </span>
  );
}

/**
 * Service traffic map (design/DESIGN.md §6.4, item 4): gateway → tasks →
 * notifier and postgres, with dots flowing along the calls, and the latest
 * p95 of each service under it.
 *
 * Everything shown comes from the `slo.sample` events of the round on
 * screen. What makes a service or a call red is decided in trafficState.ts,
 * from those numbers alone: Red's attack is read only once the round is
 * over, to mark the service it hit.
 *
 * The dots are CSS animations. They stop while the block is off screen or
 * the tab hidden, and give way to a still picture (a chevron on each call)
 * under reduced motion or when no reading arrived for a while.
 */
export function TrafficMap() {
  const titleId = useId();
  const roundId = useLive(selectCurrentRoundId);
  const points = useLive(selectSlo(roundId));
  const attackedAt = useLive(selectAttackedAt(roundId));
  const phases = useLive(selectPhases(roundId));
  const attack = useLive(selectRevealedAttack(roundId));
  const reducedMotion = usePrefersReducedMotion();
  const stale = useStaleReading(points.at(-1)?.seq ?? null);
  const { observe, state: motion } = useMotionGate<HTMLDivElement>();

  const traffic = useMemo(
    () => trafficState(points, calmEnd(attackedAt, phases)),
    [points, attackedAt, phases],
  );
  const hasRound = roundId !== null;
  const note = trafficNote(hasRound, traffic, stale);
  const announcement = [
    stale && t.note.stale(STALE_SECONDS),
    announceTraffic(traffic),
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <Card as="section" className={styles.block} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <ErrorRate reading={traffic.errors} />
      </div>

      <div ref={observe} data-motion={motion}>
        <TrafficDiagram
          traffic={traffic}
          animated={traffic.sampled && !stale && !reducedMotion}
          attacked={
            attack === null ? [] : faultsOf(attack).map((fault) => fault.target)
          }
          label={describeTraffic(hasRound, traffic, stale, attack)}
        />
      </div>

      <ServiceCards traffic={traffic} />

      <p className={styles.note} data-note={note}>
        {note === "legend" && (
          <Badge tone="amber" className={styles.estimate}>
            {t.estimate}
          </Badge>
        )}
        {note === "stale" ? t.note.stale(STALE_SECONDS) : t.note[note]}
      </p>

      {/* Not `role="status"`: the header owns the status of the screen. */}
      <div aria-live="polite" aria-atomic="true" data-announcement>
        <VisuallyHidden>{announcement}</VisuallyHidden>
      </div>
    </Card>
  );
}
