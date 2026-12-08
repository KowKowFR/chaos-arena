import { messages } from "../../i18n/index.ts";
import type { ConnectionStatus } from "../../live/index.ts";
import { AnimatedText } from "../../motion/AnimatedText.tsx";
import type { UsageCall, UsageReport } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatCount, formatUsd } from "../../ui/format.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import blocks from "./blocks.module.css";
import styles from "./KpiCards.module.css";
import { costLine, perWinLine, periodLine } from "./kpis.ts";
import {
  barHeights,
  currentRate,
  refereeNow,
  sparkline,
  useWallClock,
} from "./rate.ts";

const t = messages.usage;

/** Whether the stream is open, next to the tokens it moves. */
function LiveStatus({ connection }: { connection: ConnectionStatus }) {
  const open = connection === "open";
  return (
    <span className={styles.live}>
      <span
        className={classNames(
          styles.dot,
          open && styles.dotOpen,
          open && "ca-live",
        )}
        aria-hidden="true"
      />
      {t.live[connection]}
    </span>
  );
}

interface RateProps {
  calls: readonly UsageCall[];
  generatedAt: string;
  receivedAt: number;
  running: boolean;
}

/**
 * The current rate and its sparkline (`rate.ts`), brought up to date every
 * second while on screen. The only figure that does not count up: it is
 * already a live reading.
 */
function RateCard({ calls, generatedAt, receivedAt, running }: RateProps) {
  const now = refereeNow(generatedAt, receivedAt, useWallClock(running));
  const rate = Math.round(currentRate(calls, now));
  const heights = barHeights(sparkline(calls, now));

  return (
    <Card className={styles.kpi}>
      <dt className={styles.label}>{t.kpis.rate}</dt>
      <dd className={`tabular-nums ${styles.value}`}>
        {formatCount(rate)}
        <span className={styles.unit}> {t.kpis.rateUnit}</span>
      </dd>
      <dd className={styles.spark}>
        <span className={styles.bars} aria-hidden="true">
          {heights.map((height, index) => (
            <span
              // A bar is a position of the window, whatever it holds.
              key={index}
              className={styles.bar}
              style={{
                height: `${height.toFixed(0)}px`,
                opacity: (0.35 + index / 40).toFixed(2),
              }}
            />
          ))}
        </span>
        <VisuallyHidden>{t.kpis.rateWindow}</VisuallyHidden>
      </dd>
    </Card>
  );
}

interface KpiCardsProps {
  report: UsageReport;
  /** The count-up of the entrance, from 0 to 1. */
  progress: number;
  connection: ConnectionStatus;
  /** When the report was received, on the `Date.now()` clock. */
  receivedAt: number;
  /** Whether the screen is in sight: the rate follows the clock only then. */
  running: boolean;
  className?: string;
}

/**
 * The four figures at the top (design/DESIGN.md §6.7): tokens consumed,
 * credits used, tokens per won round and the current rate. The first three
 * count up from zero when the period changes; tokens and credits then move
 * with every call the stream delivers (`kpis.ts` has the definitions).
 */
export function KpiCards({
  report,
  progress,
  connection,
  receivedAt,
  running,
  className,
}: KpiCardsProps) {
  const tokens = report.totals.total.total_tokens;
  const cost = report.totals.total.cost_micro_usd;
  const perWin = report.blue_tokens_per_resolved_round;

  return (
    <dl className={classNames(styles.kpis, className)}>
      <Card className={styles.kpi}>
        <dt className={styles.label}>
          <span>{t.kpis.tokens}</span>
          <LiveStatus connection={connection} />
        </dt>
        <dd className={`tabular-nums ${styles.value}`}>
          <AnimatedText label={formatCount(tokens)}>
            {formatCount(Math.round(tokens * progress))}
          </AnimatedText>
        </dd>
        <dd className={styles.sub}>{periodLine(report)}</dd>
      </Card>

      <Card className={styles.kpi}>
        <dt className={styles.label}>
          <span>{t.kpis.credits}</span>
          <Badge tone="amber" className={blocks.estimate}>
            {t.estimate}
          </Badge>
        </dt>
        <dd className={`tabular-nums ${styles.value}`}>
          <AnimatedText label={formatUsd(cost)}>
            {formatUsd(Math.round(cost * progress))}
          </AnimatedText>
        </dd>
        <dd className={styles.sub}>{costLine(report)}</dd>
      </Card>

      <Card className={styles.kpi}>
        <dt className={styles.label}>{t.kpis.perWin}</dt>
        <dd className={`tabular-nums ${styles.value}`}>
          {perWin === null ? (
            t.none
          ) : (
            <AnimatedText label={formatCount(perWin)}>
              {formatCount(Math.round(perWin * progress))}
            </AnimatedText>
          )}
        </dd>
        <dd className={styles.sub}>{perWinLine(report)}</dd>
      </Card>

      <RateCard
        calls={report.recent_calls}
        generatedAt={report.generated_at}
        receivedAt={receivedAt}
        running={running}
      />
    </dl>
  );
}
