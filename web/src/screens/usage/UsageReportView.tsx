import { messages } from "../../i18n/index.ts";
import type { ConnectionStatus } from "../../live/index.ts";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import type { UsageReport } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { classNames } from "../../ui/classNames.ts";
import blocks from "./blocks.module.css";
import { BudgetCard } from "./BudgetCard.tsx";
import { EfficiencyCard } from "./EfficiencyCard.tsx";
import { KpiCards } from "./KpiCards.tsx";
import { ModelDonut } from "./ModelDonut.tsx";
import { modelColors, type ModelNames } from "./models.ts";
import { reportSubject } from "./period.ts";
import { RecentCalls } from "./RecentCalls.tsx";
import { RoundTable } from "./RoundTable.tsx";
import { TokenChart } from "./TokenChart.tsx";
import styles from "./UsagePage.module.css";
import { useEntrance } from "./useEntrance.ts";

const t = messages.usage;

interface UsageReportViewProps {
  report: UsageReport;
  names: ModelNames;
  /** The state of the live stream: whether the figures are live. */
  connection: ConnectionStatus;
  /** When the report was received, on the `Date.now()` clock. */
  receivedAt: number;
}

/**
 * The blocks of the Usage screen for one report, in the order of the
 * mockup: the four figures; the token chart and the model donut; the
 * budget, Blue's efficiency and the recent calls; the per-round table.
 *
 * The count-up runs while the blocks are in sight in a visible tab, at once
 * under reduced motion, and starts over for a new subject (`reportSubject`):
 * a new report of the same subject, or a call from the stream, only moves
 * the numbers.
 */
export function UsageReportView({
  report,
  names,
  connection,
  receivedAt,
}: UsageReportViewProps) {
  const reduced = usePrefersReducedMotion();
  const { observe, running, state } = useMotionGate<HTMLDivElement>();
  const progress = useEntrance(reportSubject(report), {
    running,
    instant: reduced,
  });
  const colors = modelColors(report.by_model, report.blue_efficiency);

  return (
    <div ref={observe} data-motion={state} className={styles.blocks}>
      <KpiCards
        className={`ca-up ${styles.delay1}`}
        report={report}
        progress={progress}
        connection={connection}
        receivedAt={receivedAt}
        running={running}
      />

      <div className={`ca-up ${styles.delay2} ${styles.pair}`}>
        <TokenChart report={report} progress={progress} />
        <ModelDonut
          report={report}
          names={names}
          colors={colors}
          progress={progress}
        />
      </div>

      <div className={`ca-up ${styles.delay3} ${styles.trio}`}>
        <BudgetCard budget={report.budget} progress={progress} />
        <EfficiencyCard
          efficiency={report.blue_efficiency}
          names={names}
          colors={colors}
          progress={progress}
        />
        <RecentCalls
          calls={report.recent_calls}
          names={names}
          live={connection === "open"}
          rotate={running && !reduced}
        />
      </div>

      <RoundTable
        className={`ca-up ${styles.delay3}`}
        report={report}
        progress={progress}
      />

      <p className={styles.notes}>
        <Badge
          tone="amber"
          className={classNames(blocks.estimate, styles.notesBadge)}
        >
          {t.estimate}
        </Badge>
        {t.notes}
      </p>
    </div>
  );
}
