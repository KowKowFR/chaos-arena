import { messages } from "../../i18n/index.ts";
import { AnimatedText } from "../../motion/AnimatedText.tsx";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { SideChip } from "../../ui/SideChip.tsx";
import { LatencyChart } from "./LatencyChart.tsx";
import styles from "./LivePreview.module.css";
import { SampleBadge } from "./SampleBadge.tsx";
import { useSampleMatch } from "./useSampleMatch.ts";

const t = messages.home.preview;

/** The head dot of the chart reaches each new value over this time, in ms. */
const HEAD_MS = 100;

/**
 * Live preview card of the Home page (design/DESIGN.md §6.2): a window with
 * the two scores and Blue's terminal on the left, the p95 latency chart on
 * the right. The match it shows is sample data for now, hence the badge.
 *
 * Nothing here is a live region: the card changes ten times a second, and a
 * screen reader reads it only when the user goes to it.
 */
export function LivePreview() {
  const { observe, running, state } = useMotionGate<HTMLElement>();
  const match = useSampleMatch(running);
  const { terminal } = match;

  return (
    <section
      ref={observe}
      data-motion={state}
      className={`ca-up ${styles.section}`}
      aria-label={t.label}
    >
      <div className={styles.card}>
        <div className={styles.chrome}>
          <span className={styles.dots} aria-hidden="true">
            <span />
            <span />
            <span />
          </span>
          <span className={styles.round}>
            {match.namespace} · {t.round} {match.round}
            <SampleBadge />
          </span>
          <span className={styles.clock}>
            <span className={`ca-live ${styles.liveDot}`} aria-hidden="true" />
            {match.clock}
          </span>
        </div>

        <div className={styles.body}>
          <div className={styles.sides}>
            <div className={styles.side}>
              <span className={styles.sideName}>
                <SideChip side="red" />
                {t.red} <span className={styles.model}>{match.redModel}</span>
              </span>
              <span className={styles.sideScore}>{match.redScore}</span>
            </div>
            <div className={styles.side}>
              <span className={styles.sideName}>
                <SideChip side="blue" />
                {t.blue} <span className={styles.model}>{match.blueModel}</span>
              </span>
              <span className={styles.sideScore}>{match.blueScore}</span>
            </div>

            <div className={styles.terminal}>
              {terminal.history.map((line) => (
                <div key={line} className={`${styles.line} ${styles.past}`}>
                  <span className={styles.actor}>{t.terminalActor}</span> {line}
                </div>
              ))}
              <div className={styles.line}>
                <span className={styles.actor}>{t.terminalActor}</span>{" "}
                {/* A screen reader gets the whole line, not each letter. */}
                <AnimatedText label={terminal.line}>
                  {terminal.typed}
                  <span className={`ca-caret ${styles.caret}`} />
                </AnimatedText>
              </div>
            </div>
          </div>

          <div className={styles.chartColumn}>
            <div className={styles.chartHeader}>
              <span>
                {t.latency} · {match.service}
              </span>
              <span
                className={`${styles.latency} ${match.degraded ? styles.degraded : styles.healthy}`}
              >
                {match.latencyMs} {t.latencyUnit}
              </span>
            </div>
            <LatencyChart
              seriesMs={match.latencySeriesMs}
              label={t.chartLabel}
              headMs={HEAD_MS}
            />
          </div>
        </div>
      </div>
    </section>
  );
}
