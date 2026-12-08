import type { ReactNode } from "react";
import { messages } from "../../../i18n/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import styles from "./TrafficMap.module.css";
import {
  SERVICES,
  type ServiceReading,
  type TrafficState,
} from "./trafficState.ts";
import { formatDeltaMs, formatMs } from "./trafficText.ts";

const t = messages.live.traffic;

/** Third line of a card: the state in words, so color is not the only sign. */
function statusLine({ status, delta }: ServiceReading): ReactNode {
  if (status === "unknown") {
    // Keeps the height of the line while there is nothing to say.
    return " ";
  }
  if (status === "slow" && delta !== null) {
    return (
      <>
        {t.slowBy(formatDeltaMs(delta))}
        <VisuallyHidden> {t.slowBySpoken}</VisuallyHidden>
      </>
    );
  }
  return t.status[status];
}

/**
 * The three small cards under the diagram: the latest p95 of each service,
 * a dash when it has none, and its state. Every line is always there and
 * the numbers are tabular, so a new sample moves nothing.
 */
export function ServiceCards({ traffic }: { traffic: TrafficState }) {
  return (
    <dl className={styles.cards}>
      {SERVICES.map((name) => {
        const reading = traffic.services[name];
        return (
          <div
            key={name}
            className={classNames(
              styles.stat,
              reading.status === "slow" && styles.statSlow,
            )}
            data-card={name}
            data-status={reading.status}
          >
            <dt className={styles.statName}>
              {name}
              <VisuallyHidden> {t.p95}</VisuallyHidden>
            </dt>
            <dd className={styles.statValue}>
              {reading.value === null ? (
                <>
                  <span aria-hidden="true">{t.noValue}</span>
                  <VisuallyHidden>{t.noValueSpoken}</VisuallyHidden>
                </>
              ) : (
                formatMs(reading.value)
              )}
            </dd>
            <dd className={styles.statStatus}>{statusLine(reading)}</dd>
          </div>
        );
      })}
    </dl>
  );
}
