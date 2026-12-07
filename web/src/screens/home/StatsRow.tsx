import { messages } from "../../i18n/index.ts";
import { CountUp } from "../../motion/CountUp.tsx";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import shared from "./shared.module.css";
import styles from "./StatsRow.module.css";

const t = messages.home.stats;

// Facts about the product, not sample data: the fault catalogue has eight
// kinds, a tournament runs up to 20 rounds, the model picker offers five
// models, and no agent ever holds cluster credentials.
const stats = [
  { value: 8, label: t.faultTypes, healthy: false },
  { value: 20, label: t.rounds, healthy: false },
  { value: 5, label: t.models, healthy: false },
  { value: 0, label: t.clusterAccess, healthy: true },
];

/** The count starts once this share of the row is on screen. */
const VISIBLE_SHARE = 0.4;

/**
 * Stats row of the Home page (design/DESIGN.md §6.2): four numbers counting
 * up from zero when the row scrolls into view.
 */
export function StatsRow() {
  const { observe, running, state } = useMotionGate<HTMLElement>({
    threshold: VISIBLE_SHARE,
  });
  const reducedMotion = usePrefersReducedMotion();

  return (
    <section
      ref={observe}
      data-motion={state}
      className={`ca-reveal ${shared.container} ${styles.section}`}
      aria-label={t.label}
    >
      <ul className={styles.grid} role="list">
        {stats.map(({ value, label, healthy }) => (
          <li key={label} className={`ca-lift ${styles.card}`}>
            <div
              className={
                healthy ? `${styles.number} ${styles.healthy}` : styles.number
              }
            >
              <CountUp
                value={value}
                running={running}
                instant={reducedMotion}
              />
            </div>
            <div className={styles.label}>{label}</div>
          </li>
        ))}
      </ul>
    </section>
  );
}
