import { useId, useMemo } from "react";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { formatClock } from "./labels.ts";
import type { ReplayStep } from "./steps.ts";
import {
  formatDuration,
  readMarkers,
  timelineRows,
  timelineSummary,
} from "./timeline.ts";
import styles from "./TimelineCard.module.css";

const t = messages.replay.timeline;

interface TimelineCardProps {
  steps: readonly ReplayStep[];
  titles: readonly string[];
  /** `log.markers` as served: checked here. */
  markers: unknown;
  /** The step on screen in the player. */
  selected: number;
  /** Opens step `index` in the player. */
  onSelect(index: number): void;
  className?: string;
}

function duration(ms: number | null): string {
  return ms === null ? t.summary.none : formatDuration(ms);
}

/**
 * The "Timeline" card: the whole round on one table, steps and referee
 * markers in order, with the time of day, the round clock and how long each
 * line lasted. A step line opens the step in the player above.
 */
export function TimelineCard({
  steps,
  titles,
  markers,
  selected,
  onSelect,
  className,
}: TimelineCardProps) {
  const titleId = useId();
  const read = useMemo(() => readMarkers(markers), [markers]);
  const rows = useMemo(
    () => timelineRows(steps, titles, read),
    [steps, titles, read],
  );
  const summary = useMemo(() => timelineSummary(steps, read), [steps, read]);
  if (rows.length === 0) {
    return null;
  }
  const figures = [
    [t.summary.firstAction, summary.firstActionMs],
    [t.summary.diagnosis, summary.diagnosisMs],
    [t.summary.recovery, summary.recoveryMs],
    [t.summary.modelRed, summary.modelMs.red],
    [t.summary.modelBlue, summary.modelMs.blue],
  ] as const;

  return (
    <Card
      as="section"
      aria-labelledby={titleId}
      className={classNames(styles.card, className)}
    >
      <h2 id={titleId} className={styles.title}>
        {t.title}
      </h2>
      <p className={styles.intro}>{t.intro}</p>
      <dl className={styles.summary}>
        {figures.map(([label, ms]) => (
          <div key={label} className={styles.figure}>
            <dt>{label}</dt>
            <dd>{duration(ms)}</dd>
          </div>
        ))}
      </dl>
      <div className={styles.scroll}>
        <table className={styles.table}>
          <thead>
            <tr>
              <th scope="col">{t.columns.time}</th>
              <th scope="col">{t.columns.clock}</th>
              <th scope="col">{t.columns.who}</th>
              <th scope="col">{t.columns.what}</th>
              <th scope="col" className={styles.number}>
                {t.columns.model}
              </th>
              <th scope="col" className={styles.number}>
                {t.columns.duration}
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr
                key={row.key}
                className={classNames(
                  styles.row,
                  row.stepIndex === null && styles.marker,
                  row.stepIndex === selected && styles.selected,
                )}
                aria-current={row.stepIndex === selected ? "step" : undefined}
              >
                <td className={styles.mono}>{row.time}</td>
                <td className={styles.mono}>{formatClock(row.offsetMs)}</td>
                <td>
                  <span className={classNames(styles.who, styles[row.tone])}>
                    {row.who}
                  </span>
                </td>
                <td>
                  {row.stepIndex === null ? (
                    row.what
                  ) : (
                    <button
                      type="button"
                      className={styles.open}
                      aria-label={t.open(row.what)}
                      onClick={() => onSelect(row.stepIndex ?? 0)}
                    >
                      {row.what}
                    </button>
                  )}
                  {row.detail !== "" && (
                    <span className={styles.detail}>
                      {row.stepIndex === null ? ` · ${row.detail}` : row.detail}
                    </span>
                  )}
                </td>
                <td className={classNames(styles.mono, styles.number)}>
                  {row.modelMs === null ? "" : formatDuration(row.modelMs)}
                </td>
                <td className={classNames(styles.mono, styles.number)}>
                  {row.untilNextMs === null
                    ? ""
                    : formatDuration(row.untilNextMs)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Card>
  );
}
