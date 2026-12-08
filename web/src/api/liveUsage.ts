/**
 * A usage report of the REST API, brought up to date with the `llm.usage`
 * events the live stream delivered since.
 *
 * # How nothing is counted twice
 *
 * The report says which events it already counts: `last_seq`, the `seq` of
 * the last event of the stream it takes into account. The stream numbers
 * its events in one sequence, so a call is counted by the report when its
 * `seq` is at most `last_seq`, and only then. {@link withLiveUsage} adds
 * the calls with a greater `seq` and skips the others, whatever order the
 * report and the events arrive in:
 *
 * - a new report replaces the old one and the calls it now counts stop
 *   being added;
 * - a call the stream delivers late, after a report that counts it, is
 *   skipped.
 *
 * The function is pure and always starts from the report as the referee
 * sent it, so applying the same events again changes nothing.
 *
 * # What is brought up to date
 *
 * The sums of calls, which follow from the calls alone:
 *
 * - `totals`, `by_model` (in its order: largest `total_tokens` first, then
 *   by model id), `recent_calls` (newest first, at most
 *   {@link MAX_REPORT_RECENT_CALLS}) and the `usage` of each round of
 *   `rounds`, for the calls of the period;
 * - `overview.month` for every call of the month, `overview.tournament` for
 *   the calls of the rounds of `tournament`, `overview.round` for the calls
 *   of the latest round of `rounds`;
 * - `last_seq`, the latest call added.
 *
 * Everything else stays as the referee computed it until the next report:
 * `series` (the buckets are the referee's), `budget` (credits depend on the
 * connection of each player), `blue_efficiency` and
 * `blue_tokens_per_resolved_round` (they count finished rounds only), and
 * `rounds`, `round_count` and `tournament`, which do not gain the rounds
 * opened since. The report of a running tournament is fetched again every
 * ten seconds (`policy.ts`), so they lag by that much at most, and so does
 * anything the stream missed.
 */
import type {
  LlmUsage,
  ModelUsage,
  RoundId,
  RoundSummary,
  TournamentId,
  UsageBySide,
  UsageCall,
  UsageReport,
  UsageTotals,
} from "../types/index.ts";

/** `UsageReport::MAX_RECENT_CALLS`: the length of `recent_calls`. */
export const MAX_REPORT_RECENT_CALLS = 20;

/** One `llm.usage` event of the stream, as `selectRecentCalls` returns it. */
export type LiveCall = { seq: number; at: string; usage: LlmUsage };

/**
 * The tournament of each round the stream knows, `null` while it does not
 * know it. It tells whether a round opened after the report belongs to the
 * report's tournament.
 */
export type RoundTournaments = Readonly<Record<RoundId, TournamentId | null>>;

const NO_USAGE: UsageTotals = {
  calls: 0,
  input_tokens: 0,
  output_tokens: 0,
  cache_creation_input_tokens: 0,
  cache_read_input_tokens: 0,
  total_tokens: 0,
  duration_ms: 0,
  cost_micro_usd: 0,
};

const NO_USAGE_BY_SIDE: UsageBySide = {
  red: NO_USAGE,
  blue: NO_USAGE,
  total: NO_USAGE,
};

/** `totals` plus one call. `total_tokens` is the sum of the four counts. */
export function addCall(totals: UsageTotals, usage: LlmUsage): UsageTotals {
  return {
    calls: totals.calls + 1,
    input_tokens: totals.input_tokens + usage.input_tokens,
    output_tokens: totals.output_tokens + usage.output_tokens,
    cache_creation_input_tokens:
      totals.cache_creation_input_tokens + usage.cache_creation_input_tokens,
    cache_read_input_tokens:
      totals.cache_read_input_tokens + usage.cache_read_input_tokens,
    total_tokens:
      totals.total_tokens +
      usage.input_tokens +
      usage.output_tokens +
      usage.cache_creation_input_tokens +
      usage.cache_read_input_tokens,
    duration_ms: totals.duration_ms + usage.duration_ms,
    cost_micro_usd: totals.cost_micro_usd + usage.cost_micro_usd,
  };
}

function addToSides(sides: UsageBySide, usage: LlmUsage): UsageBySide {
  return {
    ...sides,
    [usage.side]: addCall(sides[usage.side], usage),
    total: addCall(sides.total, usage),
  };
}

function addToModels(
  models: readonly ModelUsage[],
  usage: LlmUsage,
): ModelUsage[] {
  const known = models.some((entry) => entry.model === usage.model);
  const next = known
    ? models.map((entry) =>
        entry.model === usage.model
          ? { ...entry, usage: addToSides(entry.usage, usage) }
          : entry,
      )
    : [
        ...models,
        { model: usage.model, usage: addToSides(NO_USAGE_BY_SIDE, usage) },
      ];
  return next.sort(
    (a, b) =>
      b.usage.total.total_tokens - a.usage.total.total_tokens ||
      (a.model < b.model ? -1 : a.model > b.model ? 1 : 0),
  );
}

function addToRounds(
  rounds: readonly RoundSummary[],
  usage: LlmUsage,
): RoundSummary[] {
  return rounds.map((summary) =>
    summary.round.id === usage.round_id
      ? { ...summary, usage: addToSides(summary.usage, usage) }
      : summary,
  );
}

/**
 * `report` with the calls of `calls` it does not count yet. Returns
 * `report` itself when none of them changes it.
 *
 * @param calls The latest calls of the stream (`selectRecentCalls`), in any
 *   order.
 * @param roundTournaments What the stream knows of the tournament of each
 *   round. Without it, a round opened after the report is not counted in a
 *   tournament until the next report.
 */
export function withLiveUsage(
  report: UsageReport,
  calls: readonly LiveCall[],
  roundTournaments: RoundTournaments = {},
): UsageReport {
  const counted = report.last_seq ?? -1;
  const tournamentId = report.tournament?.id ?? null;
  const reportRounds = new Set(
    report.rounds.map((summary) => summary.round.id),
  );
  // The round of `period=round`, otherwise the latest round of the
  // tournament: the round of `overview.round`.
  const latestRoundId = report.rounds.at(-1)?.round.id ?? null;
  const monthEnd = Date.parse(report.budget.period_end);

  const inMonth = (call: LiveCall) => !(Date.parse(call.at) >= monthEnd);
  const inTournament = ({ usage }: LiveCall) =>
    tournamentId !== null &&
    (reportRounds.has(usage.round_id) ||
      roundTournaments[usage.round_id] === tournamentId);
  const inRound = ({ usage }: LiveCall) => usage.round_id === latestRoundId;
  const inPeriod = {
    round: inRound,
    tournament: inTournament,
    month: inMonth,
  }[report.period];

  let {
    totals,
    overview,
    rounds,
    by_model: byModel,
    last_seq: lastSeq,
  } = report;
  const added: UsageCall[] = [];
  const seen = new Set<number>();

  for (const call of calls) {
    if (call.seq <= counted || seen.has(call.seq)) {
      continue;
    }
    seen.add(call.seq);
    const month = inMonth(call);
    const tournament = inTournament(call);
    const round = inRound(call);
    const period = inPeriod(call);
    if (!(month || tournament || round || period)) {
      continue;
    }
    const { usage } = call;
    lastSeq = Math.max(lastSeq ?? call.seq, call.seq);
    overview = {
      month: month ? addCall(overview.month, usage) : overview.month,
      tournament:
        tournament && overview.tournament !== null
          ? addCall(overview.tournament, usage)
          : overview.tournament,
      round:
        round && overview.round !== null
          ? addCall(overview.round, usage)
          : overview.round,
    };
    if (period) {
      totals = addToSides(totals, usage);
      byModel = addToModels(byModel, usage);
      rounds = addToRounds(rounds, usage);
      added.push({ seq: call.seq, at: call.at, usage });
    }
  }

  if (lastSeq === report.last_seq) {
    return report;
  }
  return {
    ...report,
    last_seq: lastSeq,
    totals,
    overview,
    by_model: byModel,
    rounds,
    recent_calls: [
      ...added.sort((a, b) => b.seq - a.seq),
      ...report.recent_calls,
    ].slice(0, MAX_REPORT_RECENT_CALLS),
  };
}
