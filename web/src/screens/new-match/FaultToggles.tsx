import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { FaultKind } from "../../types/index.ts";
import { classNames } from "../../ui/classNames.ts";
import { ToggleSwitch } from "../../ui/ToggleSwitch.tsx";
import styles from "./FaultToggles.module.css";
import { faultKinds, withAllFaults, withFault } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";

const t = messages.newMatch.rules;

interface FaultToggleProps {
  kind: FaultKind;
  /** Red may use this kind of fault. */
  allowed: boolean;
  /** It is the last kind allowed: it cannot be turned off. */
  locked: boolean;
  /** Id of the text that says why a toggle is locked. */
  lockedHintId: string;
  onChange: (allowed: boolean) => void;
}

/**
 * One kind of fault: a toggle button named after the fault and described by
 * its technique. A locked toggle stays focusable, so its reason can be read,
 * and ignores activation.
 */
function FaultToggle({
  kind,
  allowed,
  locked,
  lockedHintId,
  onChange,
}: FaultToggleProps) {
  const labelId = useId();
  const techniqueId = useId();
  const copy = t.kinds[kind];

  return (
    <button
      type="button"
      className={classNames(
        styles.toggle,
        !allowed && styles.off,
        locked && styles.locked,
      )}
      aria-pressed={allowed}
      aria-disabled={locked || undefined}
      aria-labelledby={labelId}
      aria-describedby={classNames(techniqueId, locked && lockedHintId)}
      onClick={() => {
        if (!locked) {
          onChange(!allowed);
        }
      }}
    >
      <ToggleSwitch on={allowed} />
      <span className={styles.text}>
        <span id={labelId} className={styles.label}>
          {copy.label}
        </span>
        <span id={techniqueId} className={styles.technique}>
          {copy.technique}
        </span>
      </span>
    </button>
  );
}

/**
 * The kinds of fault Red may inject (design/DESIGN.md §6.3, item 3): eight
 * toggles with the Chaos Mesh technique of each, and how many are allowed.
 * At least one stays allowed, as the referee requires: the last one cannot
 * be turned off, and the line under the toggles says why.
 */
export function FaultToggles() {
  const { form, update } = useMatchForm();
  const titleId = useId();
  const hintId = useId();
  const allowed = new Set(form.faults);
  const lastOne = allowed.size === 1;

  return (
    <div className={styles.faults}>
      <div className={styles.header}>
        <p id={titleId} className={styles.title}>
          {t.faults}
        </p>
        <p className={styles.count}>
          {t.faultCount(allowed.size, faultKinds.length)}
        </p>
        {allowed.size < faultKinds.length && (
          <button
            type="button"
            className={styles.all}
            onClick={() => update((current) => withAllFaults(current))}
          >
            {t.allFaults}
          </button>
        )}
      </div>
      <div role="group" aria-labelledby={titleId} className={styles.grid}>
        {faultKinds.map((kind) => (
          <FaultToggle
            key={kind}
            kind={kind}
            allowed={allowed.has(kind)}
            locked={lastOne && allowed.has(kind)}
            lockedHintId={hintId}
            onChange={(next) =>
              update((current) => withFault(current, kind, next))
            }
          />
        ))}
      </div>
      <p id={hintId} className={styles.hint} aria-live="polite">
        {lastOne ? t.lastFault : ""}
      </p>
    </div>
  );
}
