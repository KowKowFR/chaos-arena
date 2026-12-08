/**
 * The budget card: the API credits of the report (`budget`), whatever the
 * period shown. Two cases:
 *
 * - **Prepaid credits** (`budget.balance`), when the referee is told them:
 *   an amount bought once, counted from a day, which does not reset. The
 *   referee serves what is used and left of it, the spending per day and
 *   the rounds left at the average cost of a finished round.
 * - **The month** otherwise: `used_micro_usd` (the estimated cost of the
 *   calls of players on API credits in the current UTC month),
 *   `included_micro_usd` (the allowance of a plan with monthly credits,
 *   `null` as the referee has no setting for one) and `projected_micro_usd`
 *   (the used amount extended at the same pace to the whole month, `null`
 *   at its very start).
 *
 * Every amount is the referee's, and an estimate. The card only compares
 * them, as shares of a ring and of a bar.
 */
import type { CreditBalance, CreditBudget } from "../../types/index.ts";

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
 * What the card draws of the month of `budget`. An allowance of zero is
 * treated as no allowance: there is no share of nothing to show.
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

export type BalanceView = {
  /** The credits bought. */
  amount: number;
  used: number;
  left: number;
  /** The instant from which the calls count against the credits. */
  since: string;
  /** The share of the ring filled, from 0 to 1: the share used. */
  ring: number;
  /** The spending per day; `null` until the credits have started. */
  perDay: number | null;
  /** The finished rounds the average cost of a round is taken over. */
  roundsFinished: number;
  /** The average cost of a round; `null` before a round is finished. */
  perRound: number | null;
  /** The rounds left at that average; `null` without one. */
  roundsLeft: number | null;
  /** Nothing is left, by the estimate. */
  usedUp: boolean;
};

/** What the card draws of the prepaid credits of the report. */
export function balanceView(balance: CreditBalance): BalanceView {
  const amount = balance.amount_micro_usd;
  const used = balance.used_micro_usd;

  return {
    amount,
    used,
    left: balance.left_micro_usd,
    since: balance.since,
    ring: amount > 0 ? Math.min(1, used / amount) : 1,
    perDay: balance.used_per_day_micro_usd,
    roundsFinished: balance.rounds_finished,
    perRound: balance.used_per_round_micro_usd,
    roundsLeft: balance.rounds_left,
    usedUp: balance.left_micro_usd === 0,
  };
}
