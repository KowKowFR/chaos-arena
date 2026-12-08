/**
 * What each period of the screen is about, and the request it makes.
 *
 * | Period | Scope of `GET /api/usage` |
 * | --- | --- |
 * | This round | the round being played, or the last one played: the current round of the live store when the stream has named one, otherwise the referee's latest round |
 * | This tournament | the tournament of that round: the live store's tournament when known, otherwise the referee's latest tournament |
 * | This month | the current calendar month, in UTC |
 *
 * So when nothing is running, "This round" and "This tournament" show the
 * last round and tournament played, finished, and say so; before anything
 * was ever played the referee answers with an empty report.
 */
import type { UsageScope } from "../../api/index.ts";
import type { LiveState } from "../../live/index.ts";
import type {
  RoundId,
  TournamentId,
  UsagePeriod,
  UsageReport,
} from "../../types/index.ts";

/** The periods of the segmented control, in order. */
export const PERIODS: readonly UsagePeriod[] = ["round", "tournament", "month"];

/** The period the screen opens on, as the mockup. */
export const DEFAULT_PERIOD: UsagePeriod = "tournament";

/**
 * The tournament of the latest round the stream named (`round.opened` or
 * `round.finished`); `null` before that.
 */
export function selectLiveTournamentId(state: LiveState): TournamentId | null {
  return state.tournament.id;
}

/**
 * The scope of the report of `period`: the round or the tournament the
 * live store knows, or the referee's latest when it knows none.
 */
export function usageScope(
  period: UsagePeriod,
  roundId: RoundId | null,
  tournamentId: TournamentId | null,
): UsageScope {
  switch (period) {
    case "round":
      return { period, roundId };
    case "tournament":
      return { period, tournamentId };
    case "month":
      return { period };
  }
}

/**
 * What a report is about: its period and its round, its tournament or its
 * month. Two reports with the same subject describe the same numbers, one
 * more recent than the other; a new subject is a new set of numbers, which
 * count up again from zero.
 */
export function reportSubject(report: UsageReport): string {
  switch (report.period) {
    case "round":
      return `round:${report.rounds[0]?.round.id ?? "none"}`;
    case "tournament":
      return `tournament:${report.tournament?.id ?? "none"}`;
    case "month":
      return `month:${report.budget.period_start}`;
  }
}
