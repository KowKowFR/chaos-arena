import type { StateAction } from "./stateProps.ts";
import styles from "./states.module.css";

/**
 * The button of a state block. While its action is busy it is disabled for
 * assistive technology but not removed from the tab order, so the keyboard
 * focus stays on it until the outcome is known.
 */
export function StateButton({ label, onClick, busy, busyLabel }: StateAction) {
  return (
    <button
      type="button"
      className={styles.button}
      aria-disabled={busy ? true : undefined}
      onClick={busy ? undefined : onClick}
    >
      {busy ? (busyLabel ?? label) : label}
    </button>
  );
}
