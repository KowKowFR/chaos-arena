import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../motion/usePrefersReducedMotion.ts";
import { useCycle } from "../../motion/useTicker.ts";
import { paths } from "../../routing/paths.ts";
import styles from "./RoundSteps.module.css";
import shared from "./shared.module.css";

const t = messages.home.steps;

// The six segments of a round, colored by who acts: Red attacks, Blue
// detects and repairs, green is the recovery.
const steps = [
  { ...t.calm, tone: "neutral" },
  { ...t.attack, tone: "red" },
  { ...t.detection, tone: "blue" },
  { ...t.repair, tone: "blue" },
  { ...t.backToGreen, tone: "green" },
  { ...t.reveal, tone: "neutral" },
];

/** The active step moves on every 1.5 s (design/DESIGN.md §6.2). */
const STEP_PERIOD_MS = 1500;

/**
 * Round steps of the Home page (design/DESIGN.md §6.2): a progress bar and
 * six cards; the active card cycles and lifts. Under reduced motion nothing
 * cycles: the bar is full and the last step is the active one.
 */
export function RoundSteps() {
  const { observe, running, state } = useMotionGate<HTMLElement>();
  const reducedMotion = usePrefersReducedMotion();
  const cycling = useCycle(
    steps.length,
    STEP_PERIOD_MS,
    running && !reducedMotion,
  );
  const active = reducedMotion ? steps.length - 1 : cycling;
  const progress = (((active + 1) / steps.length) * 100).toFixed(1);

  return (
    <section
      ref={observe}
      data-motion={state}
      className={`ca-reveal ${shared.container} ${styles.section}`}
      aria-labelledby="home-steps-title"
    >
      <div className={styles.header}>
        <div className={styles.heading}>
          <p className={`${shared.eyebrow} ${styles.eyebrow}`}>{t.eyebrow}</p>
          <h2 id="home-steps-title" className={shared.sectionTitle}>
            {t.title}
          </h2>
        </div>
        <Link to={paths.replay} className={`${shared.button} ${styles.replay}`}>
          {t.replay}
        </Link>
      </div>

      {/* Decorative: the highlight only walks through the list below. */}
      <div className={styles.track} aria-hidden="true">
        <div className={styles.fill} style={{ width: `${progress}%` }} />
      </div>

      <ol className={styles.steps} role="list">
        {steps.map((step, index) => (
          <li
            key={step.name}
            className={styles.step}
            data-tone={step.tone}
            data-active={index === active}
          >
            <div className={styles.number} aria-hidden="true">
              {String(index + 1).padStart(2, "0")}
            </div>
            <h3 className={styles.name}>{step.name}</h3>
            <p className={styles.text}>{step.text}</p>
          </li>
        ))}
      </ol>
    </section>
  );
}
