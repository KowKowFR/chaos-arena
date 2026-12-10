import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatPercent } from "./format.ts";
import styles from "./Podium.module.css";
import { podium, type Contender, type OverallLine } from "./standings.ts";

const t = messages.results.standings.podium;

/** A line that can stand on the podium. */
type Placed = Contender & { rank: number; won: number; played: number };

/** The steps in the order they stand: 2nd, 1st, 3rd. */
const STEP_ORDER = [2, 1, 3] as const;
const STEP_CLASS = { 1: styles.gold, 2: styles.silver, 3: styles.bronze };

function Steps({
  title,
  lines,
  nameOf,
}: {
  title: string;
  lines: readonly Placed[];
  nameOf: (line: Contender) => string;
}) {
  const top = podium(lines);
  if (top.length === 0) {
    return null;
  }
  return (
    <figure className={styles.podium}>
      <figcaption className={styles.podiumTitle}>{title}</figcaption>
      <ol className={styles.steps} role="list">
        {STEP_ORDER.map((place) => {
          const here = top.filter((line) => line.rank === place);
          return (
            <li
              key={place}
              className={classNames(
                styles.step,
                STEP_CLASS[place],
                here.length === 0 && styles.vacant,
              )}
            >
              {here.length === 0 ? (
                <>
                  <span className={styles.name}>—</span>
                  <span className={styles.score}>{t.empty}</span>
                </>
              ) : (
                here.map((line) => (
                  <span key={line.key} className={styles.who}>
                    <span className={styles.name}>{nameOf(line)}</span>
                    <span className={styles.score}>
                      {t.won(line.won, line.played)}
                    </span>
                  </span>
                ))
              )}
              <span className={styles.block}>
                <span className={styles.medal} aria-hidden="true">
                  {place}
                </span>
                <span className={styles.place}>{t.places[place - 1]}</span>
              </span>
            </li>
          );
        })}
      </ol>
    </figure>
  );
}

interface PodiumProps {
  overall: readonly OverallLine[];
  attack: readonly Placed[];
  defence: readonly Placed[];
  nameOf: (line: Contender) => string;
}

/**
 * The podium of the series: gold, silver and bronze overall, attacking and
 * defending; then, when several AIs fought, every one of them ranked with
 * the winner highlighted.
 */
export function Podium({ overall, attack, defence, nameOf }: PodiumProps) {
  const titleId = useId();
  const tableId = useId();
  if (overall.length === 0 && attack.length === 0 && defence.length === 0) {
    return null;
  }
  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h3 id={titleId} className={styles.title}>
        {t.title}
      </h3>
      <p className={styles.caption}>{t.caption}</p>
      <div className={styles.podiums}>
        <Steps title={t.overall} lines={overall} nameOf={nameOf} />
        <Steps title={t.attack} lines={attack} nameOf={nameOf} />
        <Steps title={t.defence} lines={defence} nameOf={nameOf} />
      </div>
      {overall.length > 1 && (
        <>
          <h4 id={tableId} className={styles.subtitle}>
            {t.table}
          </h4>
          <table className={styles.table} aria-labelledby={tableId}>
            <thead>
              <tr>
                <th scope="col">{t.columns.rank}</th>
                <th scope="col">{t.columns.model}</th>
                <th scope="col">{t.columns.won}</th>
                <th scope="col">{t.columns.rate}</th>
              </tr>
            </thead>
            <tbody>
              {overall.map((line) => (
                <tr
                  key={line.key}
                  className={classNames(line.rank === 1 && styles.winner)}
                >
                  <td>{line.rank}</td>
                  <th scope="row">
                    {nameOf(line)}
                    {line.rank === 1 && (
                      <span className={styles.badge}>{t.winner}</span>
                    )}
                  </th>
                  <td>
                    {t.won(line.won, line.played)}
                    <span className={styles.split}>
                      {" "}
                      ({line.wonAttacking} {t.columns.attacking} ·{" "}
                      {line.wonDefending} {t.columns.defending})
                    </span>
                  </td>
                  <td>{formatPercent(Math.round(line.winRate * 100))}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </Card>
  );
}
