import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { CreditBalance, CreditBudget } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { formatCount, formatUsd, formatUsdShort } from "../../ui/format.ts";
import blocks from "./blocks.module.css";
import styles from "./BudgetCard.module.css";
import { balanceView, budgetView } from "./budget.ts";
import { formatDay, formatLongDay, formatPercent } from "./format.ts";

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

interface CreditRingProps {
  /** The share of the ring filled, from 0 to 1. */
  share: number;
  /** The count-up of the entrance, from 0 to 1. */
  progress: number;
  /** The text in the middle. */
  center: string;
  /** What the ring says to assistive technology. */
  label: string;
}

/** The credit ring of the mockup: a track, the share filled, a figure. */
function CreditRing({ share, progress, center, label }: CreditRingProps) {
  return (
    <svg
      className={styles.ring}
      width="110"
      height="110"
      viewBox="0 0 42 42"
      role="img"
      aria-label={label}
    >
      <circle
        className={styles.track}
        cx="21"
        cy="21"
        r="17"
        fill="none"
        strokeWidth="4"
      />
      {share > 0 && (
        <circle
          className={styles.arc}
          cx="21"
          cy="21"
          r="17"
          fill="none"
          strokeWidth="4"
          strokeLinecap="round"
          transform="rotate(-90 21 21)"
          strokeDasharray={`${(RING * share * progress).toFixed(2)} ${RING.toFixed(2)}`}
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
  );
}

interface BudgetCardProps {
  budget: CreditBudget;
  /** The count-up of the entrance, from 0 to 1: ring and bars grow with it. */
  progress: number;
}

/**
 * Budget card (design/DESIGN.md §6.7): the API credits in a ring, and what
 * they will look like at the pace so far. `budget.ts` has what each amount
 * is; every one of them is an estimate, as the badge says.
 *
 * When the referee is told prepaid credits, the card shows them: what is
 * used of the amount since the day they start, what is left, the spending
 * per day and the rounds left at the average cost of a round. Otherwise it
 * shows the month: until the referee is told a monthly allowance, the ring
 * holds what was used, without a total, and the card says the allowance is
 * not configured: no amount of the mockup stands in for it.
 */
export function BudgetCard({ budget, progress }: BudgetCardProps) {
  const titleId = useId();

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

      {budget.balance === null ? (
        <MonthCredits budget={budget} progress={progress} />
      ) : (
        <PrepaidCredits balance={budget.balance} progress={progress} />
      )}
    </Card>
  );
}

/**
 * The prepaid credits: the share used in the ring, the amounts and the day
 * they count from, then the spending per day and the rounds left at the
 * average, with the reminder that the bill is not this estimate.
 */
function PrepaidCredits({
  balance,
  progress,
}: {
  balance: CreditBalance;
  progress: number;
}) {
  const p = t.budget.prepaid;
  const view = balanceView(balance);
  const since = formatDay(view.since);

  return (
    <>
      <div className={styles.gauge}>
        <CreditRing
          share={view.ring}
          progress={progress}
          center={formatPercent(view.used * progress, view.amount)}
          label={p.gauge(formatPercent(view.used, view.amount))}
        />
        <div className={styles.facts}>
          <p className={styles.strong}>{p.credits}</p>
          <p className={styles.muted}>
            {p.usedOf(formatUsd(view.used), formatUsdShort(view.amount), since)}
          </p>
          <p className={styles.muted}>{p.left(formatUsd(view.left))}</p>
        </div>
      </div>

      <div className={styles.projection}>
        <p className={styles.row}>
          <span>{p.pace}</span>
          <span className={`tabular-nums ${styles.amount}`}>
            {view.perDay === null ? t.none : p.perDay(formatUsd(view.perDay))}
          </span>
        </p>
        <p className={styles.row}>
          <span>{p.roundsLeft}</span>
          <span className={`tabular-nums ${styles.amount}`}>
            {view.roundsLeft === null
              ? t.none
              : p.about(formatCount(view.roundsLeft))}
          </span>
        </p>
        <p className={styles.note}>
          {view.perRound === null
            ? p.noAverage
            : p.average(formatUsd(view.perRound), view.roundsFinished, since)}
        </p>
        {view.usedUp && (
          <p className={styles.warning}>
            <span className={styles.warningDot} aria-hidden="true" />
            {p.usedUp}
          </p>
        )}
        <p className={styles.note}>{p.bill}</p>
      </div>
    </>
  );
}

/**
 * The credits of the month: the share of the allowance used in the ring,
 * or what was used without a total, then the end-of-month projection on a
 * bar and the reminder that credits do not roll over.
 */
function MonthCredits({
  budget,
  progress,
}: {
  budget: CreditBudget;
  progress: number;
}) {
  const view = budgetView(budget);
  const used = formatUsd(view.used);
  const center =
    view.included === null
      ? used
      : formatPercent(view.used * progress, view.included);

  return (
    <>
      <div className={styles.gauge}>
        <CreditRing
          share={view.ring}
          progress={progress}
          center={center}
          label={
            view.included === null
              ? t.budget.gaugeNoAllowance(used)
              : t.budget.gauge(formatPercent(view.used, view.included))
          }
        />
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
    </>
  );
}
