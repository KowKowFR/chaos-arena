import { QueryView, useModels } from "../../api/index.ts";
import { messages } from "../../i18n/index.ts";
import type { ModelCatalogue } from "../../types/index.ts";
import { ConnectionCard } from "./ConnectionCard.tsx";
import { MatchFormProvider } from "./MatchFormProvider.tsx";
import styles from "./NewMatchPage.module.css";
import { RulesCard } from "./RulesCard.tsx";
import { SideCard } from "./SideCard.tsx";
import { SummaryBar } from "./SummaryBar.tsx";

const t = messages.newMatch;

/**
 * The form, once the catalogue is there: the blocks of the screen, one under
 * the other.
 */
function MatchSetup({ catalogue }: { catalogue: ModelCatalogue }) {
  return (
    <MatchFormProvider catalogue={catalogue}>
      <div className={`ca-up ${styles.delay2} ${styles.sides}`}>
        <SideCard side="red" />
        <SideCard side="blue" />
      </div>
      <div className={`ca-up ${styles.delay3}`}>
        <ConnectionCard />
      </div>
      <div className={`ca-up ${styles.delay3}`}>
        <RulesCard />
      </div>
      <div className={`ca-up ${styles.delay3}`}>
        <SummaryBar />
      </div>
    </MatchFormProvider>
  );
}

/**
 * New match (design/DESIGN.md §6.3): who plays each side, how the agents
 * reach Claude, the rules, and the launch.
 *
 * Everything the form offers comes from the model catalogue of the referee
 * (`GET /api/models`): the models, the connections and whether each is
 * available, the default configuration, the per-round estimates. Until the
 * catalogue is loaded the screen shows why instead of the form, with the
 * shared loading and error states: a form built from defaults of its own
 * would offer models and connections the referee may not have, and could
 * not start anything anyway, since the referee checks every configuration
 * against that same catalogue.
 *
 * The screen name is the `<h1>`, as on every screen, so it matches the
 * document title and the navigation; the large line under it is its tagline.
 */
export function NewMatchPage() {
  const catalogue = useModels();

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

        <div className={styles.sections}>
          <QueryView query={catalogue} loadingLabel={t.loading}>
            {(data) => <MatchSetup catalogue={data} />}
          </QueryView>
        </div>
      </div>
    </div>
  );
}
