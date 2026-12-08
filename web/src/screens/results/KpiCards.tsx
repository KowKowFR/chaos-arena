import { messages } from "../../i18n/index.ts";
import { AnimatedText } from "../../motion/AnimatedText.tsx";
import { useCountUp } from "../../motion/useCountUp.ts";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import styles from "./KpiCards.module.css";
import { formatParts, type Kpi } from "./kpis.ts";

const t = messages.results.kpis;

interface KpiCardsProps {
  kpis: readonly Kpi[];
}

/**
 * The four KPI cards of a tab (design/DESIGN.md §6.5). Their numbers count
 * up from zero once (design/DESIGN.md §5) while the cards are on screen,
 * and again when the tab changes: the parent keys them by tab. A refresh of
 * a running matchup shows its new numbers at once, without counting again.
 * A screen reader gets the final values only.
 */
export function KpiCards({ kpis }: KpiCardsProps) {
  const { observe, running } = useMotionGate<HTMLUListElement>();
  const reducedMotion = usePrefersReducedMotion();
  const progress = useCountUp(1, { running, instant: reducedMotion });

  return (
    <ul ref={observe} className={styles.grid} role="list" aria-label={t.label}>
      {kpis.map((kpi) => (
        <li key={kpi.id} className={styles.card}>
          <p className={styles.label}>{kpi.label}</p>
          <p className={`tabular-nums ${styles.value}`}>
            <AnimatedText label={formatParts(kpi.parts, { spoken: true })}>
              {formatParts(kpi.parts, { progress })}
            </AnimatedText>
          </p>
          <p className={styles.sub}>{kpi.sub}</p>
        </li>
      ))}
    </ul>
  );
}
