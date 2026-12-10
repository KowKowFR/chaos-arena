import { parriedBy } from "../../rules/defences.ts";
import { Jargon } from "../../ui/Jargon.tsx";
import { messages } from "../../i18n/index.ts";
import type { FaultKind } from "../../types/index.ts";
import styles from "./Attacks.module.css";
import shared from "./shared.module.css";

const t = messages.home.attacks;
const counters = messages.fight.advice.counters;
const names = messages.fight.faults;

const defences = messages.defences;

/** The defences of the game that parry `kind`, by name, with where. */
function inGame(kind: FaultKind): string {
  const keys = parriedBy(kind);
  if (keys.length === 0) {
    return defences.none;
  }
  return keys
    .map(
      (key) => `${defences.items[key].label} (${defences.items[key].parries})`,
    )
    .join(" · ");
}

/** The id of the section, for a link to `/#attacks`. */
export const ATTACKS_ID = "attacks";

/** The kinds of fault, in the order of the catalogue. */
const KINDS = Object.keys(t.faults) as FaultKind[];

/**
 * « Attaques et parades »: every fault Red can launch, what it breaks, the
 * counter that would have stopped it in advance, and what Blue does when
 * nothing was prepared.
 */
export function Attacks() {
  return (
    <section
      id={ATTACKS_ID}
      className={`${shared.container} ${styles.section}`}
      aria-labelledby="home-attacks-title"
    >
      <p className={shared.eyebrow}>{t.eyebrow}</p>
      <h2 id="home-attacks-title" className={shared.sectionTitle}>
        {t.title}
      </h2>
      <p className={styles.intro}>{t.intro}</p>
      <ul className={styles.list} role="list">
        {KINDS.map((kind) => (
          <li key={kind} className={styles.entry}>
            <h3 className={styles.name}>{names[kind]}</h3>
            <dl className={styles.rows}>
              <dt>{t.does}</dt>
              <dd>
                <Jargon text={t.faults[kind].does} />
              </dd>
              <dt>{t.prevent}</dt>
              <dd>
                <Jargon text={counters[kind]} />
              </dd>
              <dt>{defences.inGame}</dt>
              <dd>{inGame(kind)}</dd>
              <dt>{t.react}</dt>
              <dd>
                <Jargon text={t.faults[kind].react} />
              </dd>
            </dl>
          </li>
        ))}
      </ul>
      <p className={styles.rules}>{t.rules}</p>
    </section>
  );
}
