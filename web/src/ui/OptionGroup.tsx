import { useId, type ReactNode } from "react";
import { classNames } from "./classNames.ts";
import styles from "./OptionGroup.module.css";

export interface OptionItem<Value extends string> {
  value: Value;
  /** Name of the option. It is the accessible name of its radio button. */
  title: string;
  /** Short label shown next to the title, usually a `Badge`. */
  badge?: ReactNode;
  /** One line under the title. */
  description?: string;
  /** Content at the end of a row, such as an indicator. */
  trailing?: ReactNode;
  /**
   * Why the option cannot be selected right now, in a few words: "Not
   * available on the referee". Setting it disables the option. It keeps its
   * place, dimmed, with this reason under its description; the arrow keys
   * skip it and a click does nothing. The reason is read with the option.
   */
  unavailable?: string;
}

/** Either a text label or the id of the visible element(s) that name the group. */
type GroupName =
  { label: string; labelledBy?: never } | { label?: never; labelledBy: string };

type OptionGroupProps<Value extends string> = GroupName & {
  options: readonly OptionItem<Value>[];
  /** Value of the selected option. */
  value: Value;
  /** Called with the value of the option the user selects. */
  onChange: (value: Value) => void;
  /**
   * Color of the selected option: the color of a side, or neutral when the
   * choice belongs to neither. Defaults to neutral.
   */
  accent?: "red" | "blue" | "neutral";
  /**
   * `rows` stacks full-width rows with the radio dot first (default).
   * `cards` lays the options out side by side, the radio dot in the corner.
   */
  layout?: "rows" | "cards";
  className?: string;
};

/**
 * Group of selectable option rows (design/DESIGN.md §4), where exactly one
 * option is selected.
 *
 * It is a native radio group: every option is a `<label>` around a real
 * radio button, so the keyboard behaves as users expect from one. Tab
 * enters the group on the selected option and leaves it; the arrow keys
 * move to the previous or next option and select it; Space selects the
 * focused option. The title names the radio button; the badge, the
 * description, the reason it is unavailable and the trailing content
 * describe it.
 */
export function OptionGroup<Value extends string>({
  label,
  labelledBy,
  options,
  value,
  onChange,
  accent = "neutral",
  layout = "rows",
  className,
}: OptionGroupProps<Value>) {
  const groupId = useId();

  return (
    <div
      role="radiogroup"
      aria-label={label}
      aria-labelledby={labelledBy}
      className={classNames(styles[layout], styles[accent], className)}
    >
      {options.map((option, index) => {
        const selected = option.value === value;
        const titleId = `${groupId}-${index}-title`;
        const badgeId = option.badge ? `${groupId}-${index}-badge` : undefined;
        const descriptionId = option.description
          ? `${groupId}-${index}-description`
          : undefined;
        const unavailableId = option.unavailable
          ? `${groupId}-${index}-unavailable`
          : undefined;
        const trailingId = option.trailing
          ? `${groupId}-${index}-trailing`
          : undefined;
        const describedBy = classNames(
          badgeId,
          descriptionId,
          unavailableId,
          trailingId,
        );

        return (
          <label
            key={option.value}
            className={classNames(
              styles.option,
              selected && styles.selected,
              option.unavailable && styles.unavailable,
            )}
          >
            <input
              type="radio"
              className={styles.input}
              name={groupId}
              value={option.value}
              checked={selected}
              disabled={Boolean(option.unavailable)}
              onChange={() => onChange(option.value)}
              aria-labelledby={titleId}
              aria-describedby={describedBy || undefined}
            />
            <span className={styles.dot} aria-hidden="true" />
            <span className={styles.body}>
              <span className={styles.heading}>
                <span id={titleId} className={styles.title}>
                  {option.title}
                </span>
                {option.badge && (
                  <span id={badgeId} className={styles.badge}>
                    {option.badge}
                  </span>
                )}
              </span>
              {option.description && (
                <span id={descriptionId} className={styles.description}>
                  {option.description}
                </span>
              )}
              {option.unavailable && (
                <span id={unavailableId} className={styles.reason}>
                  {option.unavailable}
                </span>
              )}
            </span>
            {option.trailing && (
              <span id={trailingId} className={styles.trailing}>
                {option.trailing}
              </span>
            )}
          </label>
        );
      })}
    </div>
  );
}
