import type { ReactNode } from "react";
import styles from "./Badge.module.css";
import { classNames } from "./classNames.ts";

export type BadgeTone = "neutral" | "red" | "blue" | "green" | "amber";

interface BadgeProps {
  /**
   * Meaning of the badge. Red and blue are reserved for the two sides, green
   * means healthy, amber means sample or estimated data. Defaults to neutral.
   */
  tone?: BadgeTone;
  className?: string;
  children: ReactNode;
}

/** Badge or pill (design/DESIGN.md §4): a short label on a tinted background. */
export function Badge({ tone = "neutral", className, children }: BadgeProps) {
  return (
    <span className={classNames(styles.badge, styles[tone], className)}>
      {children}
    </span>
  );
}
