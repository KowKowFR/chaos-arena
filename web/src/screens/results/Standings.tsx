import { useId, useMemo, type ReactNode } from "react";
import { Link } from "react-router";
import { locale, messages } from "../../i18n/index.ts";
import { replayPath } from "../../routing/paths.ts";
import type { TournamentResults } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatUsd } from "../../ui/format.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { timingText } from "../../rules/timing.ts";
import { formatDuration, formatPercent } from "./format.ts";
import {
  attackRanking,
  champion,
  defenceRanking,
  overallRanking,
  duels,
  type AttackLine,
  type Contender,
  type DefenceLine,
  type Best,
  type Duel,
  type SpecialityRow,
  specialities,
} from "./standings.ts";
import { Podium } from "./Podium.tsx";
import styles from "./Standings.module.css";

const t = messages.results.standings;

function nameOf(contender: Contender | string): string {
  const key = typeof contender === "string" ? contender : contender.key;
  const baselines: Readonly<Record<string, string>> = t.baselines;
  return Object.hasOwn(baselines, key) ? (baselines[key] ?? key) : key;
}

function Dash() {
  return (
    <>
      <span aria-hidden="true" className={styles.muted}>
        {messages.results.none}
      </span>
      <VisuallyHidden>{messages.results.noneSpoken}</VisuallyHidden>
    </>
  );
}

function orDash<T>(value: T | null, show: (value: T) => ReactNode) {
  return value === null ? <Dash /> : show(value);
}

function TrophyIcon() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M8 21h8M12 17v4M7 4h10v5a5 5 0 0 1-10 0V4ZM7 6H4v1a3 3 0 0 0 3 3M17 6h3v1a3 3 0 0 1-3 3" />
    </svg>
  );
}

function DuelCard({ duel, limitMs }: { duel: Duel; limitMs: number | null }) {
  return (
    <div className={styles.duel}>
      {duel.models.map((model, index) => {
        const winner = duel.winner === model;
        return (
          <div
            key={model}
            className={classNames(styles.seat, winner && styles.winnerSeat)}
          >
            <span className={styles.model}>{model}</span>
            {winner && (
              <span className={styles.winnerTag}>
                <TrophyIcon />
                {t.duels.won}
              </span>
            )}
            <span className={styles.wins}>{duel.wins[index]}</span>
          </div>
        );
      })}
      {duel.winner === null && <p className={styles.draw}>{t.duels.draw}</p>}
      <VisuallyHidden>
        {t.duels.scoreSpoken(duel.wins[0], duel.wins[1])}
      </VisuallyHidden>
      <div className={styles.stripHead}>{t.duels.strip}</div>
      <ol className={styles.strip} role="list">
        {duel.rounds.map((round) => {
          const winner = duel.models[round.winner];
          const attacker = duel.models[round.attacker];
          return (
            <li key={round.id}>
              <Link
                to={replayPath(round.id)}
                className={classNames(
                  styles.cell,
                  round.winner === 0 ? styles.first : styles.second,
                  round.attacker === round.winner && styles.attackWin,
                )}
                aria-label={t.duels.round(round.number, attacker, winner)}
                title={[
                  t.duels.round(round.number, attacker, winner),
                  timingText({
                    attackMs: round.attackMs,
                    defenceMs: round.defenceMs,
                    limitMs,
                    winner: round.side,
                  }),
                ]
                  .filter(Boolean)
                  .join("\n")}
              >
                {round.number}
              </Link>
            </li>
          );
        })}
      </ol>
      <ol className={styles.times} role="list">
        {duel.rounds.map((round) => {
          const text = timingText({
            attackMs: round.attackMs,
            defenceMs: round.defenceMs,
            limitMs: null,
            winner: round.side,
          });
          return text === "" ? null : (
            <li key={round.id}>
              <span className={styles.timesRound}>
                {t.duels.roundShort(round.number)}
              </span>{" "}
              {text}
            </li>
          );
        })}
      </ol>
    </div>
  );
}

function Bracket({
  all,
  limitMs,
}: {
  all: readonly Duel[];
  limitMs: number | null;
}) {
  const titleId = useId();
  const best = champion(all);
  return (
    <Card
      as="section"
      aria-labelledby={titleId}
      className={classNames(styles.card, styles.bracketCard)}
    >
      <h3 id={titleId} className={styles.title}>
        {t.duels.title}
      </h3>
      <p className={styles.caption}>{t.duels.caption}</p>
      <ul className={styles.legend} role="list">
        <li>
          <span className={classNames(styles.swatch, styles.first)} />
          {t.duels.legend.first}
        </li>
        <li>
          <span className={classNames(styles.swatch, styles.second)} />
          {t.duels.legend.second}
        </li>
        <li>
          <span className={classNames(styles.swatch, styles.attackWin)} />
          {t.duels.legend.attack}
        </li>
      </ul>
      <div className={styles.bracket}>
        <div className={styles.round}>
          {all.map((duel) => (
            <DuelCard
              key={duel.models.join("|")}
              duel={duel}
              limitMs={limitMs}
            />
          ))}
        </div>
        <div className={styles.connector} aria-hidden="true" />
        <div className={styles.final}>
          <span className={styles.finalLabel}>{t.duels.champion}</span>
          {best === null ? (
            <span className={styles.muted}>{t.duels.noChampion}</span>
          ) : (
            <span className={styles.champion}>
              <TrophyIcon />
              {best}
            </span>
          )}
        </div>
      </div>
    </Card>
  );
}

function Who({ line }: { line: Contender }) {
  return (
    <span className={styles.who}>
      {nameOf(line)}
      {line.baseline && <span className={styles.tag}>{t.baseline}</span>}
    </span>
  );
}

function Rank({ rank }: { rank: number }) {
  return (
    <span className={classNames(styles.rank, rank === 1 && styles.gold)}>
      {rank}
    </span>
  );
}

function wonCell(won: number, played: number, rate: number) {
  return t.won(won, played, formatPercent(Math.round(rate * 100)));
}

function Ranking<T extends AttackLine | DefenceLine>({
  title,
  caption,
  side,
  lines,
  columns,
}: {
  title: string;
  caption: string;
  side: "red" | "blue";
  lines: readonly T[];
  columns: { label: string; value: (line: T) => ReactNode }[];
}) {
  const titleId = useId();
  return (
    <Card className={styles.card}>
      <h3 id={titleId} className={classNames(styles.title, styles[side])}>
        {title}
      </h3>
      <p className={styles.caption}>{caption}</p>
      <div
        className={styles.scroll}
        role="region"
        aria-labelledby={titleId}
        tabIndex={0}
      >
        <table className={styles.table} aria-labelledby={titleId}>
          <thead>
            <tr>
              <th scope="col">{t.columns.rank}</th>
              <th scope="col">{t.columns.who}</th>
              {columns.map((column) => (
                <th scope="col" key={column.label}>
                  {column.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {lines.map((line) => (
              <tr
                key={line.key}
                className={classNames(line.rank === 1 && styles.top)}
              >
                <td>
                  <Rank rank={line.rank} />
                </td>
                <th scope="row">
                  <Who line={line} />
                </th>
                {columns.map((column) => (
                  <td key={column.label} className={styles.number}>
                    {column.value(line)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Card>
  );
}

const ATTACK_COLUMNS: {
  label: string;
  value: (line: AttackLine) => ReactNode;
}[] = [
  {
    label: t.columns.won,
    value: (line) => wonCell(line.won, line.played, line.winRate),
  },
  {
    label: t.columns.chosen,
    value: (line) =>
      line.baseline ? (
        <Dash />
      ) : (
        <span className={line.chosen < line.played ? styles.warn : undefined}>
          {t.chosen(line.chosen, line.played)}
        </span>
      ),
  },
  {
    label: t.columns.mistakesCaused,
    value: (line) =>
      new Intl.NumberFormat(locale, {
        maximumFractionDigits: 2,
      }).format(line.mistakesPerRound),
  },
  {
    label: t.columns.detection,
    value: (line) => orDash(line.detectionMedianMs, formatDuration),
  },
  {
    label: t.columns.costPerRound,
    value: (line) => formatUsd(Math.round(line.costPerRoundMicroUsd)),
  },
];

const DEFENCE_COLUMNS: {
  label: string;
  value: (line: DefenceLine) => ReactNode;
}[] = [
  {
    label: t.columns.won,
    value: (line) => wonCell(line.won, line.played, line.winRate),
  },
  {
    label: t.columns.detection,
    value: (line) => orDash(line.detectionMedianMs, formatDuration),
  },
  {
    label: t.columns.recovery,
    value: (line) => orDash(line.recoveryMedianMs, formatDuration),
  },
  { label: t.columns.mistakes, value: (line) => line.mistakes },
  { label: t.columns.useless, value: (line) => line.uselessActions },
  {
    label: t.columns.costPerWin,
    value: (line) =>
      orDash(line.costPerWinMicroUsd, (cost) => formatUsd(Math.round(cost))),
  },
];

function BestCell({
  best,
  describe,
}: {
  best: Best | null;
  describe: (best: Best) => string;
}) {
  if (best === null) {
    return <span className={styles.muted}>{t.specialities.nobody}</span>;
  }
  return (
    <div className={styles.best}>
      <span className={styles.bestName}>
        <Who line={best} />
        {best.specialist && !best.tied && (
          <Badge tone="amber">{t.specialities.specialist}</Badge>
        )}
        {best.tied && <span className={styles.tag}>{t.specialities.tied}</span>}
      </span>
      <span className={styles.bestWhy}>{describe(best)}</span>
    </div>
  );
}

function SpecialityTable({
  title,
  rows,
  label,
}: {
  title: string;
  rows: readonly SpecialityRow[];
  label: (key: string) => string;
}) {
  const titleId = useId();
  if (rows.length === 0) {
    return null;
  }
  return (
    <>
      <h4 id={titleId} className={styles.subtitle}>
        {title}
      </h4>
      <div
        className={styles.scroll}
        role="region"
        aria-labelledby={titleId}
        tabIndex={0}
      >
        <table className={styles.table} aria-labelledby={titleId}>
          <thead>
            <tr>
              <th scope="col">{t.specialities.columns.what}</th>
              <th scope="col">{t.specialities.columns.defence}</th>
              <th scope="col">{t.specialities.columns.attack}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.key}>
                <th scope="row">
                  <span className={styles.techno}>{label(row.key)}</span>
                  <span className={styles.bestWhy}>
                    {t.specialities.rounds(row.rounds)}
                  </span>
                </th>
                <td>
                  <BestCell
                    best={row.defence}
                    describe={(best) =>
                      t.specialities.defence(
                        best.won,
                        best.played,
                        best.detectionMedianMs === null
                          ? null
                          : formatDuration(best.detectionMedianMs),
                      )
                    }
                  />
                </td>
                <td>
                  <BestCell
                    best={row.attack}
                    describe={(best) =>
                      t.specialities.attack(best.won, best.played)
                    }
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

function Specialities({ results }: { results: TournamentResults }) {
  const titleId = useId();
  const { byFault, byService } = useMemo(
    () => specialities(results),
    [results],
  );
  if (byFault.length === 0 && byService.length === 0) {
    return null;
  }
  const faults: Readonly<Record<string, string>> = messages.results.faults;
  const services: Readonly<Record<string, string>> = t.specialities.services;
  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h3 id={titleId} className={styles.title}>
        {t.specialities.title}
      </h3>
      <p className={styles.caption}>{t.specialities.caption}</p>
      <SpecialityTable
        title={t.specialities.byFault}
        rows={byFault}
        label={(key) => faults[key] ?? key}
      />
      <SpecialityTable
        title={t.specialities.byService}
        rows={byService}
        label={(key) => services[key] ?? key}
      />
    </Card>
  );
}

interface StandingsProps {
  results: TournamentResults;
  className?: string;
}

/**
 * The standings of the series, above the tabs: the duels as a bracket
 * ending on the champion, and the attackers and defenders ranked. Nothing
 * when the series has no round that counts.
 */
export function Standings({ results, className }: StandingsProps) {
  const titleId = useId();
  const all = useMemo(() => duels(results), [results]);
  const attack = useMemo(() => attackRanking(results), [results]);
  const defence = useMemo(() => defenceRanking(results), [results]);
  const overall = useMemo(() => overallRanking(results), [results]);
  if (all.length === 0 && attack.length === 0 && defence.length === 0) {
    return null;
  }
  return (
    <section
      aria-labelledby={titleId}
      className={classNames(styles.section, className)}
    >
      <h2 id={titleId} className={styles.heading}>
        {t.title}
      </h2>
      <p className={styles.intro}>{t.intro}</p>
      <Podium
        overall={overall}
        attack={attack}
        defence={defence}
        nameOf={nameOf}
      />
      {all.length > 0 && <Bracket all={all} limitMs={null} />}
      <div className={styles.rankings}>
        {attack.length > 0 && (
          <Ranking
            title={t.attack.title}
            caption={t.attack.caption}
            side="red"
            lines={attack}
            columns={ATTACK_COLUMNS}
          />
        )}
        {defence.length > 0 && (
          <Ranking
            title={t.defence.title}
            caption={t.defence.caption}
            side="blue"
            lines={defence}
            columns={DEFENCE_COLUMNS}
          />
        )}
      </div>
      <Specialities results={results} />
    </section>
  );
}
