import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { paths } from "../../routing/paths.ts";
import styles from "./CallToAction.module.css";
import shared from "./shared.module.css";

const t = messages.home;

/** Dark call-to-action band closing the Home page (design/DESIGN.md §6.2). */
export function CallToAction() {
  return (
    <section
      className={`ca-reveal ${shared.container} ${styles.section}`}
      aria-labelledby="home-cta-title"
    >
      <div className={styles.band}>
        <div className={styles.copy}>
          <h2 id="home-cta-title" className={styles.title}>
            {t.cta.title}
          </h2>
          <p className={styles.text}>{t.cta.text}</p>
        </div>
        <Link
          to={paths.newMatch}
          className={`${shared.button} ${shared.inverted}`}
        >
          {t.cta.setUpMatch}
        </Link>
      </div>
    </section>
  );
}

/** Footer of the Home page: what the project is, and its version. */
export function HomeFooter() {
  return (
    <footer className={styles.footer}>
      <div className={`${shared.container} ${styles.footerRow}`}>
        <span>{t.footer.about}</span>
        <span className={styles.version}>{t.footer.version}</span>
      </div>
    </footer>
  );
}
