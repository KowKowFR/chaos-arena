import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { Side, UsageReport } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { SideChip } from "../../ui/SideChip.tsx";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import blocks from "./blocks.module.css";
import {
  CHART_HEIGHT,
  CHART_WIDTH,
  GRID_YS,
  chartModel,
  chartPaths,
} from "./chart.ts";
import styles from "./TokenChart.module.css";

const t = messages.usage;

/** Blue first, as the mockup's legend: it is the upper band. */
const LEGEND: readonly Side[] = ["blue", "red"];

interface TokenChartProps {
  report: UsageReport;
  /** The count-up of the entrance, from 0 to 1. */
  progress: number;
}

/**
 * Stacked token chart (design/DESIGN.md §6.7): Red's tokens and, stacked on
 * them, Blue's, over the period (`chart.ts` has what each period draws). On
 * entrance the stack grows with the count-up and is revealed from left to
 * right. The text alternative gives the totals of both sides and the
 * busiest round or day.
 */
export function TokenChart({ report, progress }: TokenChartProps) {
  const titleId = useId();
  const summaryId = useId();
  const model = chartModel(report);
  const paths = chartPaths(model.points, progress);

  return (
    <Card as="section" className={blocks.card} aria-labelledby={titleId}>
      <div className={blocks.titleRow}>
        <h2 id={titleId} className={blocks.title}>
          {model.title}
        </h2>
        <ul className={styles.legend} role="list" aria-label={t.chart.legend}>
          {LEGEND.map((side) => (
            <li key={side} className={styles.key}>
              <SideChip side={side} />
              {t.sides[side]}
            </li>
          ))}
        </ul>
      </div>

      <div className={styles.plot}>
        <svg
          className={styles.svg}
          viewBox={`0 0 ${CHART_WIDTH} ${CHART_HEIGHT}`}
          role="img"
          aria-label={t.chart.label}
          aria-describedby={summaryId}
        >
          {GRID_YS.map((y) => (
            <line
              key={y}
              className={styles.grid}
              x1="0"
              y1={y}
              x2={CHART_WIDTH}
              y2={y}
            />
          ))}
          <path
            className={`${styles.series} ${styles.blueArea}`}
            d={paths.blueArea}
          />
          <path
            className={`${styles.series} ${styles.redArea}`}
            d={paths.redArea}
          />
          <path
            className={`${styles.series} ${styles.line} ${styles.blueLine}`}
            d={paths.blueLine}
          />
          <path
            className={`${styles.series} ${styles.line} ${styles.redLine}`}
            d={paths.redLine}
          />
          {progress < 1 && (
            <rect
              className={styles.reveal}
              x="0"
              y="0"
              width={CHART_WIDTH}
              height={CHART_HEIGHT}
              transform={`translate(${(CHART_WIDTH * progress).toFixed(0)} 0)`}
            />
          )}
        </svg>
        {model.empty && (
          <p className={styles.empty} aria-hidden="true">
            {t.chart.empty}
          </p>
        )}
      </div>

      <div className={`tabular-nums ${styles.axis}`} aria-hidden="true">
        {model.axis.map((label, index) => (
          // The left edge, the middle and the right edge.
          <span key={index}>{label}</span>
        ))}
      </div>

      <VisuallyHidden as="p" id={summaryId}>
        {model.summary}
      </VisuallyHidden>
    </Card>
  );
}
