/**
 * What the usage card shows, computed from what the live store holds: the
 * sums of the `llm.usage` events, per side and per round.
 *
 * "Tokens" is the number the read API calls `total_tokens` (docs of
 * `GET /api/usage`): input, output, cache writes and cache reads. Costs are
 * the agents' own estimates, in millionths of a US dollar.
 */
import type { LiveState, UsageTotals } from "../../../live/index.ts";
import type { CreditBudget } from "../../../types/index.ts";

/** All the tokens of `usage`: input, output, cache writes and cache reads. */
export function totalTokens(usage: UsageTotals | null): number {
  if (usage === null) {
    return 0;
  }
  return (
    usage.inputTokens +
    usage.outputTokens +
    usage.cacheCreationInputTokens +
    usage.cacheReadInputTokens
  );
}

export type TokenSplit = {
  /** Tokens of both sides. */
  total: number;
  /**
   * Share of each side, as whole percents that add up to 100. A side that
   * used tokens never reads 0, and the other one never reads 100. `null`
   * when no token was used: there is nothing to split.
   */
  redPercent: number | null;
  bluePercent: number | null;
  /** Share of each side for the bar, in percent, to one decimal. */
  redWidth: number;
  blueWidth: number;
};

/** The Red/Blue split of the tokens of a round. */
export function tokenSplit(redTokens: number, blueTokens: number): TokenSplit {
  const total = redTokens + blueTokens;
  if (total <= 0) {
    return {
      total: 0,
      redPercent: null,
      bluePercent: null,
      redWidth: 0,
      blueWidth: 0,
    };
  }
  let redPercent = Math.round((redTokens / total) * 100);
  if (redTokens > 0 && redPercent === 0) {
    redPercent = 1;
  }
  if (blueTokens > 0 && redPercent === 100) {
    redPercent = 99;
  }
  const redWidth = Number(((redTokens / total) * 100).toFixed(1));
  return {
    total,
    redPercent,
    bluePercent: 100 - redPercent,
    redWidth,
    blueWidth: Number((100 - redWidth).toFixed(1)),
  };
}

/** What the store knows of the usage of the current tournament. */
export type TournamentUsage = {
  /**
   * Rounds whose model calls are added up here: the rounds of the
   * tournament the store holds, except those known only by their end (a
   * round that finished before the page joined says nothing of its calls).
   */
  rounds: number;
  /**
   * Whether these rounds are the whole tournament so far: every round from
   * the first to the current one, each received from its opening without a
   * hole. Otherwise the sums below are those of the rounds seen, and must
   * not be shown as the total of the tournament.
   */
  complete: boolean;
  calls: number;
  tokens: number;
  costMicroUsd: number;
};

const NO_TOURNAMENT: TournamentUsage = {
  rounds: 0,
  complete: false,
  calls: 0,
  tokens: 0,
  costMicroUsd: 0,
};

/**
 * The usage of the tournament of the current round, as far as the store
 * knows it. The store keeps the five most recent rounds and starts where
 * the stream was joined, so this is the total of the tournament only while
 * `complete` is true; the real total is in `GET /api/usage`.
 */
export function tournamentUsage(state: LiveState): TournamentUsage {
  const currentId = state.roundOrder.at(-1);
  if (currentId === undefined) {
    return NO_TOURNAMENT;
  }
  const current = state.rounds[currentId];
  // The store may still hold the last rounds of the previous tournament.
  const rounds = state.roundOrder
    .map((id) => state.rounds[id])
    .filter(
      (round) =>
        round === current ||
        (current.tournamentId !== null &&
          round.tournamentId === current.tournamentId),
    );
  const numbers = rounds.map((round) => round.number);
  const complete =
    current.tournamentId !== null &&
    rounds.every((round) => !round.incomplete) &&
    numbers.every((number, index) => number === index + 1);

  const usage: TournamentUsage = {
    rounds: 0,
    complete,
    calls: 0,
    tokens: 0,
    costMicroUsd: 0,
  };
  for (const round of rounds) {
    const calls = round.agents.red.usage.calls + round.agents.blue.usage.calls;
    // A round received whole counts, even without a call; a round missed in
    // part counts for the calls that were received.
    if (round === current || !round.incomplete || calls > 0) {
      usage.rounds += 1;
    }
    for (const side of ["red", "blue"] as const) {
      const totals = round.agents[side].usage;
      usage.calls += totals.calls;
      usage.tokens += totalTokens(totals);
      usage.costMicroUsd += totals.costMicroUsd;
    }
  }
  return usage;
}

/**
 * {@link tournamentUsage} as a selector that answers with the same object
 * as long as nothing in it changed, so a component reading through it does
 * not render on the events that do not concern usage. One instance per
 * component: keep it in `useState`.
 */
export function createTournamentUsageSelector(): (
  state: LiveState,
) => TournamentUsage {
  let last = NO_TOURNAMENT;
  return (state) => {
    const next = tournamentUsage(state);
    const same =
      next.rounds === last.rounds &&
      next.complete === last.complete &&
      next.calls === last.calls &&
      next.tokens === last.tokens &&
      next.costMicroUsd === last.costMicroUsd;
    if (!same) {
      last = next;
    }
    return last;
  };
}

/**
 * The monthly API credits: what the card reads of the `budget` of
 * `GET /api/usage`, which can be passed as it is. `used_micro_usd` is an
 * estimate, like the costs it adds up; `included_micro_usd` is `null` when
 * the referee was not told the allowance of the plan.
 */
export type MonthlyCredits = Pick<
  CreditBudget,
  "used_micro_usd" | "included_micro_usd"
>;

/**
 * SAMPLE DATA, for the sample round of `/live?demo=1` only: the month of the
 * mockup ($23.40 used out of $100) before the rounds played on screen.
 */
export const SAMPLE_CREDITS: MonthlyCredits = {
  used_micro_usd: 23_400_000,
  included_micro_usd: 100_000_000,
};

/** Share of the monthly credits used, in percent, between 0 and 100. */
export function creditsUsedPercent(credits: MonthlyCredits): number | null {
  const included = credits.included_micro_usd;
  if (included === null || included <= 0) {
    return null;
  }
  const share = (credits.used_micro_usd / included) * 100;
  return Number(Math.min(100, Math.max(0, share)).toFixed(1));
}

const COUNT = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });
const CENTS = new Intl.NumberFormat("en-US", {
  style: "currency",
  currency: "USD",
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
const DOLLARS = new Intl.NumberFormat("en-US", {
  style: "currency",
  currency: "USD",
  maximumFractionDigits: 0,
});

/** "12,345". */
export function formatCount(count: number): string {
  return COUNT.format(count);
}

/**
 * An amount in millionths of a US dollar as "$0.25". An amount that is not
 * zero never reads "$0.00": below half a cent it is "<$0.01".
 */
export function formatUsd(microUsd: number): string {
  if (microUsd > 0 && microUsd < 5000) {
    return `<${CENTS.format(0.01)}`;
  }
  // Rounded to whole cents on integers: half a cent goes up, whatever the
  // binary fraction of the amount in dollars is.
  return CENTS.format(Math.round(microUsd / 10_000) / 100);
}

/** A round amount without its cents ("$100"), any other as `formatUsd`. */
export function formatUsdShort(microUsd: number): string {
  return microUsd % 1_000_000 === 0
    ? DOLLARS.format(microUsd / 1_000_000)
    : formatUsd(microUsd);
}
