import { useEffect, useId, useState } from "react";
import { messages } from "../../i18n/index.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import type { DefenceStats } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import styles from "./FaultBars.module.css";
import { formatPercent } from "./format.ts";
import type { FaultRow, Series } from "./matchups.ts";
import { percentOf, rateOf } from "./stats.ts";

const t = messages.results;

/** Which series a bar shows: A in blue, B muted. */
type SeriesKey = "a" | "b";

/**
 * The fill of one bar. Its width eases from where it was (design/DESIGN.md
 * §5, .9 s): from zero when the bar appears, from the value of the previous
 * tab when the tab changes. Under reduced motion it is at its value at once.
 */
function Fill({ rate, series }: { rate: number | null; series: SeriesKey }) {
  const reducedMotion = usePrefersReducedMotion();
  const [grown, setGrown] = useState(false);

  useEffect(() => {
    // Two frames: the browser paints the empty bar once before it grows, so
    // that the width has something to ease from.
    let frame = window.requestAnimationFrame(() => {
      frame = window.requestAnimationFrame(() => setGrown(true));
    });
    return () => window.cancelAnimationFrame(frame);
  }, []);

  const shown = (reducedMotion || grown) && rate !== null ? rate : 0;
  return (
    <div
      className={classNames(styles.fill, styles[series])}
      data-series={series}
      style={{ width: `${shown * 100}%` }}
    />
  );
}

/** The value of a bar as text: `95%`, or a dash without rounds. */
function valueOf(stats: DefenceStats | null): string {
  const percent =
    stats === null ? null : percentOf(stats.resolved, stats.rounds);
  return percent === null ? t.none : formatPercent(percent);
}

/** What a screen reader hears for a series of a row. */
function spokenOf(label: string, stats: DefenceStats | null): string {
  const percent =
    stats === null ? null : percentOf(stats.resolved, stats.rounds);
  return t.bars.series(
    label,
    stats === null || percent === null
      ? t.bars.noRound
      : t.bars.resolved(formatPercent(percent), stats.resolved, stats.rounds),
  );
}

interface FaultBarsProps {
  rows: readonly FaultRow[];
  a: Series;
  b: Series | null;
  className?: string;
}

/**
 * Resolved rounds by fault type (design/DESIGN.md §6.5): for each kind of
 * fault, the resolution rate of series A in blue and of series B muted, each
 * bar with its number at its right, so the bars read without colour. A
 * kind without rounds in a series has an empty bar and a dash, never 0%.
 * Each row is one sentence for a screen reader.
 */
export function FaultBars({ rows, a, b, className }: FaultBarsProps) {
  const titleId = useId();
  const series: { key: SeriesKey; label: string }[] = [
    { key: "a", label: a.label },
    ...(b === null ? [] : [{ key: "b" as const, label: b.label }]),
  ];

  return (
    <Card
      as="section"
      className={classNames(styles.card, className)}
      aria-labelledby={titleId}
    >
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.bars.title}
        </h2>
        <ul className={styles.legend} role="list" aria-label={t.bars.legend}>
          {series.map(({ key, label }) => (
            <li key={key} className={styles.key}>
              <span
                className={classNames(styles.swatch, styles[key])}
                aria-hidden="true"
              />
              {label}
            </li>
          ))}
        </ul>
      </div>

      <ul className={styles.rows} role="list">
        {rows.map((row) => {
          const fault = t.faults[row.kind] ?? row.kind;
          const stats = { a: row.a, b: row.b };
          return (
            <li key={row.kind} className={styles.row}>
              <span className={styles.fault} aria-hidden="true">
                {fault}
              </span>
              <div className={styles.bars} aria-hidden="true">
                {series.map(({ key }) => {
                  const of = stats[key];
                  return (
                    <div key={key} className={styles.track}>
                      <Fill
                        series={key}
                        rate={
                          of === null ? null : rateOf(of.resolved, of.rounds)
                        }
                      />
                    </div>
                  );
                })}
              </div>
              <div className={styles.values} aria-hidden="true">
                {series.map(({ key }) => (
                  <span
                    key={key}
                    className={key === "b" ? styles.bValue : undefined}
                    data-series={key}
                  >
                    {valueOf(stats[key])}
                  </span>
                ))}
              </div>
              <VisuallyHidden>
                {t.bars.summary(
                  fault,
                  series
                    .map(({ key, label }) => spokenOf(label, stats[key]))
                    .join(t.bars.seriesSeparator),
                )}
              </VisuallyHidden>
            </li>
          );
        })}
      </ul>
    </Card>
  );
}
