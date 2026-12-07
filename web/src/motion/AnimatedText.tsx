import type { ReactNode } from "react";
import styles from "./AnimatedText.module.css";

interface AnimatedTextProps {
  /** The stable text assistive technology reads: the final value. */
  label: string;
  /** What is on screen right now: typed characters, caret, running count. */
  children: ReactNode;
  className?: string;
}

/**
 * Text that animates on screen (typing, count-up). A screen reader gets
 * `label` once instead of every intermediate frame; the moving part is
 * hidden from it.
 */
export function AnimatedText({
  label,
  children,
  className,
}: AnimatedTextProps) {
  return (
    <span className={className}>
      <span className={styles.label}>{label}</span>
      <span aria-hidden="true">{children}</span>
    </span>
  );
}
