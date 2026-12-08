import type { ComponentPropsWithoutRef } from "react";
import { Card } from "./Card.tsx";
import { classNames } from "./classNames.ts";
import type { StateVariant } from "./stateProps.ts";
import styles from "./states.module.css";

interface StateFrameProps extends ComponentPropsWithoutRef<"div"> {
  variant: StateVariant;
}

/**
 * The box of a state block: a card of its own (`panel`), or nothing around
 * the content when it sits inside a card already (`inline`).
 */
export function StateFrame({ variant, className, ...rest }: StateFrameProps) {
  return variant === "panel" ? (
    <Card
      className={classNames(styles.state, styles.panel, className)}
      {...rest}
    />
  ) : (
    <div className={classNames(styles.state, className)} {...rest} />
  );
}
