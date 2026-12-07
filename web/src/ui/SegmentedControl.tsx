import { classNames } from "./classNames.ts";
import styles from "./SegmentedControl.module.css";

export interface SegmentedOption<Value extends string | number> {
  value: Value;
  label: string;
}

interface SegmentedControlProps<Value extends string | number> {
  /** Accessible name of the group: what the segments choose between. */
  label: string;
  options: readonly SegmentedOption<Value>[];
  /** Value of the active segment. */
  value: Value;
  /** Called with the value of a segment when the user activates another one. */
  onChange: (value: Value) => void;
  /** `sm` for short text labels (default), `md` for wider segments such as numbers. */
  size?: "sm" | "md";
  /** Sets the labels in Geist Mono, for numbers. */
  mono?: boolean;
  className?: string;
}

/**
 * Segmented control (design/DESIGN.md §4): a few exclusive choices on one
 * track, the active one raised.
 *
 * It is a labelled group of toggle buttons: every segment is a `<button>`
 * with `aria-pressed`, reached with Tab and activated with Enter or Space.
 * Tabs would promise a tab panel that most uses do not have (a number of
 * rounds, a period), so the toggle-button pattern fits every use.
 * Activating the pressed segment changes nothing: one segment is always on.
 */
export function SegmentedControl<Value extends string | number>({
  label,
  options,
  value,
  onChange,
  size = "sm",
  mono = false,
  className,
}: SegmentedControlProps<Value>) {
  return (
    <div
      role="group"
      aria-label={label}
      className={classNames(styles.track, className)}
    >
      {options.map((option) => {
        const pressed = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={pressed}
            className={classNames(
              styles.segment,
              styles[size],
              mono && styles.mono,
            )}
            onClick={() => {
              if (!pressed) {
                onChange(option.value);
              }
            }}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
