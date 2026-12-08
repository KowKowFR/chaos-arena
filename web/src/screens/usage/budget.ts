/**
 * The budget card: the monthly API credits of the report (`budget`), which
 * always describe the current UTC month whatever the period shown.
 *
 * Every amount is the referee's: `used_micro_usd` (the estimated cost of
 * the calls of players on API credits), `included_micro_usd` (`null` until
 * the referee is told the allowance) and `projected_micro_usd` (the used
 * amount extended at the same pace to the whole month, `null` at its very
 * start). The card only compares them, as shares of a ring and of a bar.
 */
import type { CreditBudget } from "../../types/index.ts";

export type BudgetView = {
  used: number;
  /** The allowance; `null` when it is not configured. */
  included: number | null;
  projected: number | null;
  /** The share of the ring filled, from 0 to 1: none without an allowance. */
  ring: number;
  /**
   * Widths of the projection bar, in percent of its track. The track is
   * the allowance; without one, it is the larger of the used and the
   * projected amounts, so the bar still compares the two.
   */
  usedBar: number;
  projectedBar: number;
  /** The allowance is spent. */
  usedUp: boolean;
  /** The allowance is not spent yet, but will be before the month ends. */
  overPace: boolean;
};

function percentOf(part: number, whole: number): number {
  return whole > 0 ? Math.min(100, (part / whole) * 100) : 0;
}

/**
 * What the card draws of `budget`. An allowance of zero is treated as no
 * allowance: there is no share of nothing to show.
 */
export function budgetView(budget: CreditBudget): BudgetView {
  const used = budget.used_micro_usd;
  const projected = budget.projected_micro_usd;
  const included =
    budget.included_micro_usd !== null && budget.included_micro_usd > 0
      ? budget.included_micro_usd
      : null;

  if (included === null) {
    const scale = Math.max(used, projected ?? 0);
    return {
      used,
      included,
      projected,
      ring: 0,
      usedBar: percentOf(used, scale),
      projectedBar: projected === null ? 0 : percentOf(projected, scale),
      usedUp: false,
      overPace: false,
    };
  }

  return {
    used,
    included,
    projected,
    ring: Math.min(1, used / included),
    usedBar: percentOf(used, included),
    projectedBar: projected === null ? 0 : percentOf(projected, included),
    usedUp: used >= included,
    overPace: used < included && projected !== null && projected > included,
  };
}
