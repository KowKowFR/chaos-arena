import { messages } from "../../i18n/index.ts";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import { useCycle } from "../../motion/useTicker.ts";
import { Badge } from "../../ui/Badge.tsx";
import { sampleVerdicts } from "./sampleData.ts";
import styles from "./SecurityBlock.module.css";
import shared from "./shared.module.css";

const t = messages.home.security;

/** The highlight moves to the next verdict every 2 s. */
const VERDICT_PERIOD_MS = 2000;

/**
 * Security block of the Home page (design/DESIGN.md §6.2): "No AI touches
 * the cluster." next to example referee verdicts, highlighted one after
 * another. Under reduced motion no row is highlighted.
 */
export function SecurityBlock() {
  const { observe, running, state } = useMotionGate<HTMLElement>();
  const reducedMotion = usePrefersReducedMotion();
  const cycling = useCycle(
    sampleVerdicts.length,
    VERDICT_PERIOD_MS,
    running && !reducedMotion,
  );
  const active = reducedMotion ? -1 : cycling;

  return (
    <section
      ref={observe}
      data-motion={state}
      className={`ca-reveal ${shared.container} ${styles.section}`}
      aria-labelledby="home-security-title"
    >
      <div className={styles.statement}>
        <p className={`${shared.eyebrow} ${styles.eyebrow}`}>{t.eyebrow}</p>
        <h2 id="home-security-title" className={shared.sectionTitle}>
          {t.title}
        </h2>
        <p className={styles.text}>{t.text}</p>
      </div>

      <ul className={styles.verdicts} role="list" aria-label={t.verdictsLabel}>
        {sampleVerdicts.map((verdict, index) => (
          <li
            key={verdict.call}
            className={styles.row}
            data-active={index === active}
          >
            <Badge
              tone={verdict.allowed ? "green" : "red"}
              className={styles.badge}
            >
              {verdict.allowed ? t.allowed : t.refused}
            </Badge>
            <code className={styles.call}>{verdict.call}</code>
            <span className={styles.reason}>{verdict.reason}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
