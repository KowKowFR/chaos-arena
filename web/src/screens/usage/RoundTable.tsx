import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import {
  faultsOf,
  type RoundSummary,
  type UsageReport,
} from "../../types/index.ts";
import { Badge, type BadgeTone } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatCount, formatUsd } from "../../ui/format.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import blocks from "./blocks.module.css";
import { padNumber, tournamentName } from "./format.ts";
import styles from "./RoundTable.module.css";

const t = messages.usage;

/** Red's attack, served once the round is finished; until then, hidden. */
function faultOf(summary: RoundSummary): { text: string; known: boolean } {
  if (summary.attack !== null) {
    const text = faultsOf(summary.attack)
      .map((fault) => t.faults[fault.kind])
      .join(" + ");
    return { text, known: true };
  }
  return {
    text:
      summary.round.phase === "finished" ? t.table.noAttack : t.table.hidden,
    known: false,
  };
}

/** The winner as a pill: the side in its color, or a neutral state. */
function winnerOf(summary: RoundSummary): { text: string; tone: BadgeTone } {
  const { winner, phase } = summary.round;
  if (winner !== null) {
    return { text: t.table.winners[winner], tone: winner };
  }
  if (summary.outcome === "stopped") {
    return { text: t.table.winners.stopped, tone: "neutral" };
  }
  return {
    text: phase === "finished" ? t.table.winners.none : t.table.winners.playing,
    tone: "neutral",
  };
}

/** The share of each side in a round, in whole percents adding up to 100. */
function volumeText(red: number, blue: number): string {
  const total = red + blue;
  if (total <= 0) {
    return t.table.noTokens;
  }
  const redPercent = Math.round((red / total) * 100);
  return t.table.volume(formatCount(total), redPercent, 100 - redPercent);
}

interface RoundTableProps {
  report: UsageReport;
  /** The count-up of the entrance, from 0 to 1: the bars grow with it. */
  progress: number;
  className?: string;
}

/**
 * Per-round table (design/DESIGN.md §6.7): the rounds of the period with
 * the tokens of each side, their volume as a stacked bar on the scale of
 * the largest round, the estimated cost and the winner.
 *
 * The rows are the report's `rounds`: the round itself, or the rounds of
 * the tournament in scope (for the month, the latest tournament: the
 * contract serves no other). Their tokens move with the calls the stream
 * delivers. The fault of a round being played is hidden, as the contract
 * keeps it until the round is finished.
 */
export function RoundTable({ report, progress, className }: RoundTableProps) {
  const titleId = useId();
  const rows = report.rounds;
  const largest = Math.max(
    0,
    ...rows.map((summary) => summary.usage.total.total_tokens),
  );
  const title =
    report.tournament === null
      ? t.table.titleNone
      : t.table.title(tournamentName(report.tournament, t.chart.title.unnamed));

  return (
    <Card
      as="section"
      className={classNames(styles.card, className)}
      aria-labelledby={titleId}
    >
      <div className={styles.header}>
        <h2 id={titleId} className={blocks.title}>
          {title}
        </h2>
        {report.period === "month" && report.tournament !== null && (
          <p className={styles.note}>{t.table.monthNote}</p>
        )}
      </div>

      {rows.length === 0 ? (
        <p className={styles.empty}>{t.table.empty}</p>
      ) : (
        <div
          className={styles.scroll}
          // Reachable with the keyboard when it scrolls.
          tabIndex={0}
          role="group"
          aria-labelledby={titleId}
        >
          <table className={styles.table} aria-labelledby={titleId}>
            <thead>
              <tr>
                <th scope="col">{t.table.columns.round}</th>
                <th scope="col">{t.table.columns.fault}</th>
                <th scope="col">{t.table.columns.red}</th>
                <th scope="col">{t.table.columns.blue}</th>
                <th scope="col" className={styles.volume}>
                  {t.table.columns.volume}
                </th>
                <th scope="col">
                  <span className={styles.costHead}>
                    {t.table.columns.cost}
                    <Badge tone="amber" className={blocks.estimate}>
                      {t.estimate}
                    </Badge>
                  </span>
                </th>
                <th scope="col">{t.table.columns.winner}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((summary) => {
                const { red, blue, total } = summary.usage;
                const fault = faultOf(summary);
                const winner = winnerOf(summary);
                const width = (tokens: number) =>
                  largest > 0 ? (tokens / largest) * 100 * progress : 0;
                return (
                  <tr key={summary.round.id}>
                    <td className={`tabular-nums ${styles.mono}`}>
                      {padNumber(summary.round.number)}
                    </td>
                    <td className={fault.known ? undefined : styles.muted}>
                      {fault.text}
                    </td>
                    <td className={`tabular-nums ${styles.mono}`}>
                      {formatCount(red.total_tokens)}
                    </td>
                    <td className={`tabular-nums ${styles.mono}`}>
                      {formatCount(blue.total_tokens)}
                    </td>
                    <td>
                      <div className={styles.bar} aria-hidden="true">
                        <div
                          className={styles.red}
                          style={{
                            width: `${width(red.total_tokens).toFixed(1)}%`,
                          }}
                        />
                        <div
                          className={styles.blue}
                          style={{
                            width: `${width(blue.total_tokens).toFixed(1)}%`,
                          }}
                        />
                      </div>
                      <VisuallyHidden>
                        {volumeText(red.total_tokens, blue.total_tokens)}
                      </VisuallyHidden>
                    </td>
                    <td className={`tabular-nums ${styles.mono}`}>
                      {formatUsd(total.cost_micro_usd)}
                    </td>
                    <td>
                      <Badge tone={winner.tone} className={styles.winner}>
                        {winner.text}
                      </Badge>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  );
}
