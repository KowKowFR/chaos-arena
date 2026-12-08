import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { CreditBudget } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { formatUsd, formatUsdShort } from "../../ui/format.ts";
import blocks from "./blocks.module.css";
import styles from "./BudgetCard.module.css";
import { budgetView } from "./budget.ts";
import { formatLongDay, formatPercent } from "./format.ts";

const t = messages.usage;

/** Circumference of the ring of radius 17. */
const RING = 2 * Math.PI * 17;

/** Size of the text in the ring: an amount takes more room than a percent. */
function centerSize(text: string): number {
  if (text.length <= 5) {
    return 7;
  }
  return text.length <= 7 ? 5.5 : 4.5;
}

interface BudgetCardProps {
  budget: CreditBudget;
  /** The count-up of the entrance, from 0 to 1: ring and bars grow with it. */
  progress: number;
}

/**
 * Budget card (design/DESIGN.md §6.7): the API credits of the month in a
 * ring, the end-of-month projection on a bar, and the reminder that credits
 * do not roll over. `budget.ts` has what each amount is.
 *
 * Until the referee is told the monthly allowance, the ring holds what was
 * used, without a total, and the card says the allowance is not configured:
 * no amount of the mockup stands in for it.
 */
export function BudgetCard({ budget, progress }: BudgetCardProps) {
  const titleId = useId();
  const view = budgetView(budget);
  const used = formatUsd(view.used);
  const center =
    view.included === null
      ? used
      : formatPercent(view.used * progress, view.included);

  return (
    <Card as="section" className={blocks.card} aria-labelledby={titleId}>
      <div className={blocks.titleRow}>
        <h2 id={titleId} className={blocks.title}>
          {t.budget.title}
        </h2>
        <Badge tone="amber" className={blocks.estimate}>
          {t.estimate}
        </Badge>
      </div>

      <div className={styles.gauge}>
        <svg
          className={styles.ring}
          width="110"
          height="110"
          viewBox="0 0 42 42"
          role="img"
          aria-label={
            view.included === null
              ? t.budget.gaugeNoAllowance(used)
              : t.budget.gauge(formatPercent(view.used, view.included))
          }
        >
          <circle
            className={styles.track}
            cx="21"
            cy="21"
            r="17"
            fill="none"
            strokeWidth="4"
          />
          {view.ring > 0 && (
            <circle
              className={styles.arc}
              cx="21"
              cy="21"
              r="17"
              fill="none"
              strokeWidth="4"
              strokeLinecap="round"
              transform="rotate(-90 21 21)"
              strokeDasharray={`${(RING * view.ring * progress).toFixed(2)} ${RING.toFixed(2)}`}
            />
          )}
          <text
            className={styles.center}
            x="21"
            y="23.5"
            textAnchor="middle"
            fontSize={centerSize(center)}
            fontWeight="600"
          >
            {center}
          </text>
        </svg>
        <div className={styles.facts}>
          <p className={styles.strong}>{t.budget.credits}</p>
          <p className={styles.muted}>
            {view.included === null
              ? t.budget.used(used)
              : t.budget.of(used, formatUsdShort(view.included))}
          </p>
          {view.included === null && (
            <p className={styles.muted}>{t.budget.noAllowance}</p>
          )}
          <p className={styles.muted}>
            {t.budget.resets(formatLongDay(budget.period_end))}
          </p>
        </div>
      </div>

      <div className={styles.projection}>
        <p className={styles.row}>
          <span>{t.budget.projection}</span>
          <span className={`tabular-nums ${styles.amount}`}>
            {view.projected === null ? t.none : formatUsd(view.projected)}
          </span>
        </p>
        <div className={styles.bar} aria-hidden="true">
          <div
            className={styles.projected}
            style={{ width: `${(view.projectedBar * progress).toFixed(1)}%` }}
          />
          <div
            className={styles.used}
            style={{ width: `${(view.usedBar * progress).toFixed(1)}%` }}
          />
        </div>
        {view.projected === null && (
          <p className={styles.note}>{t.budget.tooEarly}</p>
        )}
        {(view.usedUp || view.overPace) && (
          <p className={styles.warning}>
            <span className={styles.warningDot} aria-hidden="true" />
            {view.usedUp ? t.budget.usedUp : t.budget.overPace}
          </p>
        )}
        <p className={styles.note}>{t.budget.noRollover}</p>
      </div>
    </Card>
  );
}
