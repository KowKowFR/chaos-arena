import { classNames } from "./classNames.ts";
import styles from "./ToggleSwitch.module.css";

interface ToggleSwitchProps {
  /** Whether the switch shows "on". */
  on: boolean;
  className?: string;
}

/**
 * Toggle switch (design/DESIGN.md §4): a 30 × 18 track, green when on, whose
 * 14 px knob slides 12 px.
 *
 * It only draws the state. Put it inside the control that holds that state,
 * a `<button aria-pressed>` whose text names the setting: assistive
 * technology reads the button, and the switch is hidden from it.
 */
export function ToggleSwitch({ on, className }: ToggleSwitchProps) {
  return (
    <span
      className={classNames(styles.track, on && styles.on, className)}
      aria-hidden="true"
    >
      <span className={styles.knob} />
    </span>
  );
}
