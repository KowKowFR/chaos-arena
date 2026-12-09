import { useId, useMemo } from "react";
import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { replayPath } from "../../routing/paths.ts";
import type { RoundSummary } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatUsd } from "../../ui/format.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { formatClock, formatDuration } from "./format.ts";
import { roundRows, type RoundRow } from "./rounds.ts";
import styles from "./RoundsTable.module.css";

const t = messages.results;

function Dash() {
  return (
    <>
      <span aria-hidden="true" className={styles.dash}>
        {t.none}
      </span>
      <VisuallyHidden>{t.noneSpoken}</VisuallyHidden>
    </>
  );
}

function Winner({ row }: { row: RoundRow }) {
  if (row.running) {
    return (
      <span className={classNames(styles.pill, styles.neutral)}>
        {t.rounds.running}
      </span>
    );
  }
  if (row.winner === null) {
    return (
      <span className={classNames(styles.pill, styles.neutral)}>
        {t.rounds.noWinner}
      </span>
    );
  }
  return (
    <span className={classNames(styles.pill, styles[row.winner])}>
      {t.rounds.winners[row.winner]}
    </span>
  );
}

interface RoundsTableProps {
  /** The rounds of the matchup on screen. */
  rounds: readonly RoundSummary[];
  className?: string;
}

/**
 * Every round of the matchup on screen: the fault, who played each side,
 * the winner, the times and the cost, and a link to its replay. In a match
 * that swaps roles, the models change sides from one line to the next.
 */
export function RoundsTable({ rounds, className }: RoundsTableProps) {
  const titleId = useId();
  const captionId = useId();
  const rows = useMemo(() => roundRows(rounds), [rounds]);
  if (rows.length === 0) {
    return null;
  }

  return (
    <Card className={classNames(styles.card, className)}>
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t.rounds.title}
        </h2>
        <p id={captionId} className={styles.caption}>
          {t.rounds.caption}
        </p>
      </div>
      <div
        className={styles.scroll}
        role="region"
        aria-labelledby={titleId}
        tabIndex={0}
      >
        <table
          className={styles.table}
          aria-labelledby={titleId}
          aria-describedby={captionId}
        >
          <thead>
            <tr>
              <th scope="col">{t.rounds.columns.round}</th>
              <th scope="col">{t.rounds.columns.fault}</th>
              <th scope="col">{t.rounds.columns.red}</th>
              <th scope="col">{t.rounds.columns.blue}</th>
              <th scope="col">{t.rounds.columns.winner}</th>
              <th scope="col">{t.rounds.columns.detection}</th>
              <th scope="col">{t.rounds.columns.recovery}</th>
              <th scope="col">{t.rounds.columns.attempts}</th>
              <th scope="col">{t.rounds.columns.useless}</th>
              <th scope="col">{t.rounds.columns.cost}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.id}>
                <th scope="row">
                  <Link
                    className={styles.link}
                    to={replayPath(row.id)}
                    aria-label={t.rounds.replay(row.number)}
                  >
                    {t.rounds.number(row.number)}
                  </Link>
                </th>
                <td>{row.fault}</td>
                <td className={styles.model}>{row.red ?? <Dash />}</td>
                <td className={styles.model}>{row.blue ?? <Dash />}</td>
                <td>
                  <Winner row={row} />
                </td>
                <td className={styles.number}>
                  {row.detectionMs === null ? (
                    <Dash />
                  ) : (
                    formatDuration(row.detectionMs)
                  )}
                </td>
                <td className={styles.number}>
                  {row.recoveryMs === null ? (
                    <Dash />
                  ) : (
                    formatClock(row.recoveryMs)
                  )}
                </td>
                <td className={styles.number}>{row.attempts}</td>
                <td className={styles.number}>{row.uselessActions}</td>
                <td className={styles.number}>{formatUsd(row.costMicroUsd)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Card>
  );
}
