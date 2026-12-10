import { messages } from "../../i18n/index.ts";
import styles from "./HowItWorks.module.css";
import shared from "./shared.module.css";

const t = messages.home.howItWorks;

/** The colour of each step: the two AIs, then the score. */
const TONES = ["neutral", "red", "green"] as const;

/**
 * How a match works, in three plain steps, right under the hero: pick two
 * AIs, Red breaks and Blue fixes, points are counted. For someone who has
 * never heard of chaos engineering.
 */
export function HowItWorks() {
  return (
    <section
      className={`${shared.container} ${styles.section}`}
      aria-labelledby="home-how-title"
    >
      <p className={shared.eyebrow}>{t.eyebrow}</p>
      <h2 id="home-how-title" className={shared.sectionTitle}>
        {t.title}
      </h2>
      <ol className={styles.steps} role="list">
        {t.steps.map((step, index) => (
          <li
            key={step.name}
            className={styles.step}
            data-tone={TONES[index] ?? "neutral"}
          >
            <span className={styles.number} aria-hidden="true">
              {index + 1}
            </span>
            <h3 className={styles.name}>{step.name}</h3>
            <p className={styles.text}>{step.text}</p>
          </li>
        ))}
      </ol>
    </section>
  );
}
