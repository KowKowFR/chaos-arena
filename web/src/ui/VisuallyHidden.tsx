import type { ReactNode } from "react";
import { classNames } from "./classNames.ts";
import styles from "./VisuallyHidden.module.css";

interface VisuallyHiddenProps {
  /** Element to render. Defaults to a `span`, for text inside a sentence. */
  as?: "span" | "p" | "h1" | "h2";
  id?: string;
  className?: string;
  children: ReactNode;
}

/**
 * Text for assistive technologies only (design/DESIGN.md §1, "color never
 * the only signal"): what a sighted user reads from a color, a position or a
 * shape, said in words.
 */
export function VisuallyHidden({
  as: Element = "span",
  id,
  className,
  children,
}: VisuallyHiddenProps) {
  return (
    <Element id={id} className={classNames(styles.hidden, className)}>
      {children}
    </Element>
  );
}
