import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { AnimatedText } from "../../motion/AnimatedText.tsx";
import type { UsageReport } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import blocks from "./blocks.module.css";
import { formatCompact, formatPercent } from "./format.ts";
import styles from "./ModelDonut.module.css";
import { ModelName } from "./ModelName.tsx";
import { modelSlices, type ModelNames } from "./models.ts";

const t = messages.usage;

/** Circumference of the ring: r = 15.9 makes it 100 units, one per percent. */
const RING = 100;

interface ModelDonutProps {
  report: UsageReport;
  names: ModelNames;
  /** Color of each model (`modelColors`). */
  colors: ReadonlyMap<string, string>;
  /** The count-up of the entrance, from 0 to 1: the slices grow with it. */
  progress: number;
}

/**
 * Model donut (design/DESIGN.md §6.7): the share of the tokens of the
 * period each model answered, with a legend that names the model and the
 * sides that called it, both from the data (`models.ts`).
 */
export function ModelDonut({
  report,
  names,
  colors,
  progress,
}: ModelDonutProps) {
  const titleId = useId();
  const slices = modelSlices(report);
  const nameOf = (id: string) => names.get(id) ?? id;
  const label =
    slices.length === 0
      ? t.models.emptyLabel
      : t.models.label(
          slices
            .map((slice) =>
              t.models.part(nameOf(slice.model), formatPercent(slice.share, 1)),
            )
            .join(", "),
        );

  // Each slice starts where the previous one ends, and all grow together.
  const arcs: { model: string; length: number; offset: number }[] = [];
  let offset = 0;
  for (const slice of slices) {
    const length = slice.share * RING * progress;
    arcs.push({ model: slice.model, length, offset });
    offset += length;
  }

  return (
    <Card as="section" className={blocks.card} aria-labelledby={titleId}>
      <h2 id={titleId} className={blocks.title}>
        {t.models.title}
      </h2>
      <div className={styles.body}>
        <svg
          className={styles.donut}
          width="150"
          height="150"
          viewBox="0 0 42 42"
          role="img"
          aria-label={label}
        >
          <circle
            className={styles.track}
            cx="21"
            cy="21"
            r="15.9"
            fill="none"
            strokeWidth="5"
          />
          {arcs.map((arc) => (
            <circle
              key={arc.model}
              cx="21"
              cy="21"
              r="15.9"
              fill="none"
              strokeWidth="5"
              strokeLinecap="butt"
              transform="rotate(-90 21 21)"
              style={{
                stroke: colors.get(arc.model),
                strokeDasharray: `${arc.length.toFixed(2)} ${(RING - arc.length).toFixed(2)}`,
                strokeDashoffset: (-arc.offset).toFixed(2),
              }}
            />
          ))}
          <text
            className={styles.total}
            x="21"
            y="20.5"
            textAnchor="middle"
            fontSize="5.2"
            fontWeight="600"
          >
            {formatCompact(report.totals.total.total_tokens)}
          </text>
          <text
            className={styles.unit}
            x="21"
            y="26"
            textAnchor="middle"
            fontSize="2.6"
          >
            {t.models.center}
          </text>
        </svg>

        {slices.length === 0 ? (
          <p className={blocks.empty}>{t.models.empty}</p>
        ) : (
          <ul className={styles.legend} role="list">
            {slices.map((slice) => (
              <li key={slice.model}>
                <div className={styles.row}>
                  <span className={styles.name}>
                    <span
                      className={styles.dot}
                      style={{ background: colors.get(slice.model) }}
                      aria-hidden="true"
                    />
                    <ModelName id={slice.model} names={names} />
                  </span>
                  <AnimatedText
                    className={styles.percent}
                    label={formatPercent(slice.share, 1)}
                  >
                    {formatPercent(slice.share * progress, 1)}
                  </AnimatedText>
                </div>
                {slice.role !== null && (
                  <div className={styles.role}>
                    {t.models.roles[slice.role]}
                  </div>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>
    </Card>
  );
}
