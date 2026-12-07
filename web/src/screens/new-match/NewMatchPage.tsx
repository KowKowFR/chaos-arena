import { messages } from "../../i18n/index.ts";
import { ConnectionCard } from "./ConnectionCard.tsx";
import { MatchFormProvider } from "./MatchFormProvider.tsx";
import styles from "./NewMatchPage.module.css";
import { SideCard } from "./SideCard.tsx";

const t = messages.newMatch;

/**
 * New match (design/DESIGN.md §6.3): who plays each side and how the agents
 * reach Claude. The rules and the summary bar with the launch button
 * (M5-07) are not built yet.
 *
 * The screen name is the `<h1>`, as on every screen, so it matches the
 * document title and the navigation; the large line under it is its tagline.
 */
export function NewMatchPage() {
  return (
    <div className={styles.page}>
      <div className={styles.content}>
        <hgroup>
          <h1 className={`ca-up ${styles.eyebrow}`}>{t.title}</h1>
          <p className={`ca-up ${styles.delay1} ${styles.heading}`}>
            {t.heading}
          </p>
          <p className={`ca-up ${styles.delay1} ${styles.intro}`}>{t.intro}</p>
        </hgroup>

        <MatchFormProvider>
          <div className={styles.sections}>
            <div className={`ca-up ${styles.delay2} ${styles.sides}`}>
              <SideCard side="red" />
              <SideCard side="blue" />
            </div>
            <div className={`ca-up ${styles.delay3}`}>
              <ConnectionCard />
            </div>
            {/* M5-07: the rules card, then the summary bar, go here. Each is
                one more block of this column, entering with `delay3`. */}
          </div>
        </MatchFormProvider>
      </div>
    </div>
  );
}
