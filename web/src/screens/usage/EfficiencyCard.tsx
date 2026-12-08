import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { AnimatedText } from "../../motion/AnimatedText.tsx";
import type { ModelEfficiency } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { formatCount } from "../../ui/format.ts";
import blocks from "./blocks.module.css";
import styles from "./EfficiencyCard.module.css";
import { ModelName } from "./ModelName.tsx";
import { efficiencyNote, niceCeiling, type ModelNames } from "./models.ts";

const t = messages.usage;

interface EfficiencyCardProps {
  /** `blue_efficiency` of the report: Blue's models, in the report's order. */
  efficiency: readonly ModelEfficiency[];
  names: ModelNames;
  /** Color of each model (`modelColors`), as in the donut. */
  colors: ReadonlyMap<string, string>;
  /** The count-up of the entrance, from 0 to 1. */
  progress: number;
}

/**
 * "Blue efficiency by model" (design/DESIGN.md §6.7): the tokens Blue spent
 * per resolved round with each model it played, lower is better. The figure
 * is the referee's (`tokens_per_resolved_round`): a model that resolved no
 * round has none, and its note says how many rounds it played.
 */
export function EfficiencyCard({
  efficiency,
  names,
  colors,
  progress,
}: EfficiencyCardProps) {
  const titleId = useId();
  const scale = niceCeiling(
    Math.max(
      0,
      ...efficiency.map((entry) => entry.tokens_per_resolved_round ?? 0),
    ),
  );

  return (
    <Card as="section" className={blocks.card} aria-labelledby={titleId}>
      <h2 id={titleId} className={blocks.title}>
        {t.efficiency.title}
      </h2>
      <p className={styles.subtitle}>{t.efficiency.subtitle}</p>
      {efficiency.length === 0 ? (
        <p className={blocks.empty}>{t.efficiency.empty}</p>
      ) : (
        <ul className={styles.rows} role="list">
          {efficiency.map((entry) => {
            const value = entry.tokens_per_resolved_round;
            const width = value === null ? 0 : (value / scale) * 100 * progress;
            return (
              <li key={entry.model}>
                <div className={styles.row}>
                  <span className={styles.model}>
                    <ModelName id={entry.model} names={names} />
                  </span>
                  <span className={`tabular-nums ${styles.value}`}>
                    {value === null ? (
                      t.none
                    ) : (
                      <AnimatedText label={formatCount(value)}>
                        {formatCount(Math.round(value * progress))}
                      </AnimatedText>
                    )}
                  </span>
                </div>
                <div className={styles.track} aria-hidden="true">
                  <div
                    className={styles.fill}
                    style={{
                      width: `${width.toFixed(1)}%`,
                      background: colors.get(entry.model),
                    }}
                  />
                </div>
                <p className={styles.note}>{efficiencyNote(entry)}</p>
              </li>
            );
          })}
        </ul>
      )}
    </Card>
  );
}
