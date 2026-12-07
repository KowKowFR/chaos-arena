import { messages } from "../../i18n/index.ts";
import { useMotionGate } from "../../motion/useMotionGate.ts";
import "../../motion/motion.css";
import styles from "./BuiltWith.module.css";

const t = messages.home.builtWith;

/**
 * "Built with" marquee of the Home page (design/DESIGN.md §6.2). The list
 * is rendered twice so the scroll loops without a seam; the copy is hidden
 * from assistive technology.
 */
export function BuiltWith() {
  const { observe, state } = useMotionGate<HTMLElement>();

  return (
    <section
      ref={observe}
      data-motion={state}
      className={`ca-reveal ${styles.section}`}
      aria-labelledby="home-built-with-title"
    >
      <h2 id="home-built-with-title" className={styles.title}>
        {t.title}
      </h2>
      <div className={styles.viewport}>
        <div className={`motion-marquee ${styles.track}`}>
          <ul className={styles.group} role="list">
            {t.items.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
          <ul className={styles.group} aria-hidden="true">
            {t.items.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </div>
      </div>
    </section>
  );
}
