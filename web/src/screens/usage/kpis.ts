/**
 * The lines under the figures of the four cards at the top of the screen.
 *
 * | Card | Figure | Source |
 * | --- | --- | --- |
 * | Tokens consumed | `totals.total.total_tokens` | the report, plus the calls the stream delivered since |
 * | Credits used | `totals.total.cost_micro_usd`: the agents' estimated cost of the calls of the period | same |
 * | Tokens per won round | `blue_tokens_per_resolved_round` | the report: finished rounds only |
 * | Current rate | see `rate.ts` | `recent_calls` and the stream |
 */
import { messages } from "../../i18n/index.ts";
import type { UsageReport } from "../../types/index.ts";
import { formatUsd } from "../../ui/format.ts";
import { padNumber } from "./format.ts";

const t = messages.usage;

/**
 * What the period covers, under "Tokens consumed": the round and whether it
 * is still played, the rounds of the tournament so far, or what the month
 * holds. A round or a tournament that is over says so: when nothing is
 * running, the screen shows the last ones played.
 */
export function periodLine(report: UsageReport): string {
  switch (report.period) {
    case "round": {
      const summary = report.rounds[0];
      if (summary === undefined) {
        return t.kpis.noRound;
      }
      const over = summary.round.phase === "finished";
      return t.kpis.round(
        padNumber(summary.round.number),
        over ? t.statuses.finished : t.statuses.running,
      );
    }
    case "tournament": {
      const { tournament } = report;
      if (tournament === null) {
        return t.kpis.noTournament;
      }
      return t.kpis.tournament(
        report.round_count,
        tournament.config.rounds,
        t.statuses[tournament.status],
      );
    }
    case "month":
      return t.kpis.month(report.tournament_count, report.round_count);
  }
}

/** The cost of each side, under "Credits used". */
export function costLine(report: UsageReport): string {
  const { red, blue, total } = report.totals;
  return total.calls === 0
    ? t.kpis.noCall
    : t.kpis.sideCosts(
        formatUsd(red.cost_micro_usd),
        formatUsd(blue.cost_micro_usd),
      );
}

/** Under "Tokens per won round". */
export function perWinLine(report: UsageReport): string {
  return report.blue_tokens_per_resolved_round === null
    ? t.kpis.noWin
    : t.kpis.perWinPeriod;
}
