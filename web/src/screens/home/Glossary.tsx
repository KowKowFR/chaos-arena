import { messages } from "../../i18n/index.ts";
import styles from "./Glossary.module.css";
import shared from "./shared.module.css";

const t = messages.home.glossary;

/** The id of the glossary, for a link to `/#glossary`. */
export const GLOSSARY_ID = "glossary";

/**
 * The technical words the screens use (SLO, p95, pod, Red, Blue...), each
 * in one plain sentence.
 */
export function Glossary() {
  return (
    <section
      id={GLOSSARY_ID}
      className={`${shared.container} ${styles.section}`}
      aria-labelledby="home-glossary-title"
    >
      <p className={shared.eyebrow}>{t.eyebrow}</p>
      <h2 id="home-glossary-title" className={shared.sectionTitle}>
        {t.title}
      </h2>
      <p className={styles.intro}>{t.intro}</p>
      <dl className={styles.terms}>
        {t.terms.map((entry) => (
          <div key={entry.term} className={styles.entry}>
            <dt className={styles.term}>{entry.term}</dt>
            <dd className={styles.text}>{entry.text}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
