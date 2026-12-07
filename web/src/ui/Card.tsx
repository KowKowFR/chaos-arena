import type { ComponentPropsWithoutRef } from "react";
import styles from "./Card.module.css";
import { classNames } from "./classNames.ts";

interface CardProps extends ComponentPropsWithoutRef<"div"> {
  /** Element to render. Use `section` with a label when the card is a region of the page. */
  as?: "div" | "section" | "article";
  /** Adds the soft shadow, for a card that floats above the others. */
  elevated?: boolean;
}

/**
 * Card surface (design/DESIGN.md §4): `--sf` background, 1 px `--bd` border,
 * radius 18. It sets no padding, which varies between 18 and 24 px in the
 * design: the caller brings it with `className`.
 */
export function Card({
  as: Element = "div",
  elevated = false,
  className,
  ...rest
}: CardProps) {
  return (
    <Element
      className={classNames(
        styles.card,
        elevated && styles.elevated,
        className,
      )}
      {...rest}
    />
  );
}
