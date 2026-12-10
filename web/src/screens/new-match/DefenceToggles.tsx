import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { DEFENCE_KEYS, defencesOn } from "../../rules/defences.ts";
import { classNames } from "../../ui/classNames.ts";
import { Jargon } from "../../ui/Jargon.tsx";
import { ToggleSwitch } from "../../ui/ToggleSwitch.tsx";
import styles from "./FaultToggles.module.css";
import { withAllDefences, withDefence } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";

const t = messages.defences;

/**
 * The preventive defences set up before each round: a toggle each, with
 * what it does and what it parries, and a line on what nothing parries.
 */
export function DefenceToggles() {
  const { form, update } = useMatchForm();
  const titleId = useId();
  const on = defencesOn(form.defences);

  return (
    <div className={styles.faults}>
      <div className={styles.header}>
        <p id={titleId} className={styles.title}>
          {t.title}
        </p>
        <p className={styles.count}>
          {t.count(on.length, DEFENCE_KEYS.length)}
        </p>
        {on.length < DEFENCE_KEYS.length && (
          <button
            type="button"
            className={styles.all}
            onClick={() => update((current) => withAllDefences(current))}
          >
            {t.all}
          </button>
        )}
      </div>
      <p className={styles.hint}>{t.hint}</p>
      <div role="group" aria-labelledby={titleId} className={styles.grid}>
        {DEFENCE_KEYS.map((key) => {
          const copy = t.items[key];
          const active = form.defences[key];
          return (
            <button
              key={key}
              type="button"
              className={classNames(styles.toggle, !active && styles.off)}
              aria-pressed={active}
              onClick={() =>
                update((current) => withDefence(current, key, !active))
              }
            >
              <ToggleSwitch on={active} />
              <span className={styles.text}>
                <span className={styles.label}>{copy.label}</span>
                <span className={styles.technique}>
                  <Jargon
                    text={`${copy.does} ${t.parriesLabel} ${copy.parries}`}
                  />
                </span>
              </span>
            </button>
          );
        })}
      </div>
      <p className={styles.hint}>{t.unparried}</p>
    </div>
  );
}
