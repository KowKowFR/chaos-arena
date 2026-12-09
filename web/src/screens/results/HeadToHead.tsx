import { useId, type ReactNode } from "react";
import { messages } from "../../i18n/index.ts";
import type { Contender, HeadToHead, ModelRecord } from "../../types/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { formatUsd } from "../../ui/format.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { formatCount, formatDuration } from "./format.ts";
import styles from "./HeadToHead.module.css";
import { verdictOf } from "./headToHeadVerdict.ts";

const t = messages.results.headToHead;

const CONTENDERS = ["a", "b"] as const satisfies readonly Contender[];

/** A number that does not exist: a dash, words for a screen reader. */
function None() {
  return (
    <>
      <span aria-hidden="true">{messages.results.none}</span>
      <VisuallyHidden>{messages.results.noneSpoken}</VisuallyHidden>
    </>
  );
}

/** `4 / 10` on screen, "4 of 10" for a screen reader. */
function Won({ won, of }: { won: number; of: number }) {
  return (
    <>
      <span aria-hidden="true">{t.count(won, of)}</span>
      <VisuallyHidden>{t.countSpoken(won, of)}</VisuallyHidden>
    </>
  );
}

function median(ms: number | null): ReactNode {
  return ms === null ? <None /> : formatDuration(ms);
}

/** The rows of the comparison: a label and the value of each model. */
const ROWS: { label: string; value: (record: ModelRecord) => ReactNode }[] = [
  { label: t.rows.points, value: (record) => formatCount(record.points) },
  {
    label: t.rows.wonAttacking,
    value: (record) => (
      <Won won={record.won_attacking} of={record.rounds_attacking} />
    ),
  },
  {
    label: t.rows.wonDefending,
    value: (record) => (
      <Won won={record.won_defending} of={record.rounds_defending} />
    ),
  },
  {
    label: t.rows.detection,
    value: (record) => median(record.defence.detection_median_ms),
  },
  {
    label: t.rows.recovery,
    value: (record) => median(record.defence.recovery_median_ms),
  },
  {
    label: t.rows.combined,
    value: (record) => formatCount(record.combined_attacks),
  },
  {
    label: t.rows.cost,
    value: (record) => formatUsd(record.usage.cost_micro_usd),
  },
];

/**
 * The two models of a match that swaps roles every round, compared head to
 * head (`MatchupResults.head_to_head`): their points, the rounds each won
 * attacking and defending, their detection and recovery medians as
 * defender, what each cost, and the winner.
 */
export function HeadToHeadCard({
  compared,
  className,
}: {
  compared: HeadToHead;
  className?: string;
}) {
  const titleId = useId();

  return (
    <Card as="section" aria-labelledby={titleId} className={className}>
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <p className={styles.caption}>{t.caption}</p>
        <p className={styles.verdict}>
          <Badge>{verdictOf(compared)}</Badge>
        </p>
      </div>
      <div className={styles.scroll}>
        <table className={styles.table}>
          <thead>
            <tr>
              <th scope="col">
                <VisuallyHidden>{t.metric}</VisuallyHidden>
              </th>
              {CONTENDERS.map((contender) => (
                <th key={contender} scope="col" className={styles.model}>
                  {compared[contender].player.model}
                  {compared.winner === contender && (
                    <VisuallyHidden>{t.winnerSpoken}</VisuallyHidden>
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {ROWS.map((row) => (
              <tr key={row.label}>
                <th scope="row">{row.label}</th>
                {CONTENDERS.map((contender) => (
                  <td key={contender} className={styles.value}>
                    {row.value(compared[contender])}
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
