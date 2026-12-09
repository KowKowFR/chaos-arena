import { useId, type ReactNode } from "react";
import { messages } from "../../i18n/index.ts";
import type { DefenceStats } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import styles from "./FaultTable.module.css";
import { formatClock, formatDuration, formatPercent } from "./format.ts";
import type { FaultRow, MatchupTab } from "./matchups.ts";
import { percentOf, type Advantage } from "./stats.ts";

const t = messages.results;

/** A number that does not exist: a dash on screen, words for a screen reader. */
function None() {
  return (
    <>
      <span aria-hidden="true">{t.none}</span>
      <VisuallyHidden>{t.noneSpoken}</VisuallyHidden>
    </>
  );
}

/** A value, or the dash when there is none. */
function valueOr<T>(value: T | null, show: (value: T) => ReactNode): ReactNode {
  return value === null ? <None /> : show(value);
}

/** `19 / 20` on screen, "19 of 20" for a screen reader. */
function Resolved({ stats }: { stats: DefenceStats }) {
  return (
    <>
      <span aria-hidden="true">
        {t.table.count(stats.resolved, stats.rounds)}
      </span>
      <VisuallyHidden>
        {t.table.countSpoken(stats.resolved, stats.rounds)}
      </VisuallyHidden>
    </>
  );
}

/** The tone of the pill: the side that is ahead, muted for the others. */
function toneOf(
  comparison: "defence" | "attack",
  advantage: Advantage,
): "blue" | "red" | "neutral" {
  if (advantage !== "subject") {
    return "neutral";
  }
  return comparison === "defence" ? "blue" : "red";
}

function AdvantagePill({
  comparison,
  advantage,
}: {
  comparison: "defence" | "attack";
  advantage: Advantage | null;
}) {
  if (advantage === null) {
    return (
      <>
        <span aria-hidden="true" className={styles.dash}>
          {t.none}
        </span>
        <VisuallyHidden>{t.table.noComparison}</VisuallyHidden>
      </>
    );
  }
  return (
    <span
      className={classNames(styles.pill, styles[toneOf(comparison, advantage)])}
    >
      {t.table.advantages[comparison][advantage]}
    </span>
  );
}

interface FaultTableProps {
  tab: MatchupTab;
  rows: readonly FaultRow[];
  className?: string;
}

/**
 * The full table of a tab, one row per kind of fault (design/DESIGN.md
 * §6.5): the numbers of series A and, when the tab compares two series, the
 * advantage. The table scrolls inside its card when it is wider than the
 * screen (design/DESIGN.md §7), and can then be scrolled from the keyboard.
 */
export function FaultTable({ tab, rows, className }: FaultTableProps) {
  const titleId = useId();
  const captionId = useId();
  const { comparison } = tab;

  return (
    <Card className={classNames(styles.card, className)}>
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t.table.title(tab.label)}
        </h2>
        <p id={captionId} className={styles.caption}>
          {t.table.caption[comparison]}
          {tab.matchup.red.combined_attacks > 0 &&
            ` ${t.table.combined(tab.matchup.red.combined_attacks)}`}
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
              <th scope="col">{t.table.fault}</th>
              <th scope="col">{t.table.resolved}</th>
              <th scope="col">{t.table.detection}</th>
              <th scope="col">{t.table.diagnosis}</th>
              <th scope="col">{t.table.mttr}</th>
              {comparison !== "single" && (
                <th scope="col">{t.table.advantage}</th>
              )}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => {
              // A kind series A has no round of says nothing about it.
              const stats = row.a !== null && row.a.rounds > 0 ? row.a : null;
              return (
                <tr key={row.kind}>
                  <th scope="row">{t.faults[row.kind] ?? row.kind}</th>
                  <td className={styles.number}>
                    {valueOr(stats, (of) => (
                      <Resolved stats={of} />
                    ))}
                  </td>
                  <td className={styles.number}>
                    {valueOr(
                      stats?.detection_median_ms ?? null,
                      formatDuration,
                    )}
                  </td>
                  <td className={styles.number}>
                    {valueOr(
                      stats === null
                        ? null
                        : percentOf(stats.diagnosed, stats.rounds),
                      formatPercent,
                    )}
                  </td>
                  <td className={styles.number}>
                    {valueOr(stats?.recovery_median_ms ?? null, formatClock)}
                  </td>
                  {comparison !== "single" && (
                    <td>
                      <AdvantagePill
                        comparison={comparison}
                        advantage={row.advantage}
                      />
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </Card>
  );
}
