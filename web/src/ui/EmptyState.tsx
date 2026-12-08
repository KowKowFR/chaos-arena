import type { ReactNode } from "react";
import type { StateTitleElement, StateVariant } from "./stateProps.ts";
import { StateFrame } from "./StateFrame.tsx";
import styles from "./states.module.css";

interface EmptyStateProps {
  /** What is missing: "No round played yet". */
  title: string;
  /** Why, or what to do about it. */
  text?: string;
  /** Ways forward: links or buttons. */
  children?: ReactNode;
  titleAs?: StateTitleElement;
  variant?: StateVariant;
  className?: string;
}

/**
 * Shown in place of data that was fetched and holds nothing to show. It is
 * ordinary content, not a live region: nothing went wrong.
 */
export function EmptyState({
  title,
  text,
  children,
  titleAs: Title = "h2",
  variant = "panel",
  className,
}: EmptyStateProps) {
  return (
    <StateFrame variant={variant} className={className}>
      <Title className={styles.title}>{title}</Title>
      {text ? <p className={styles.text}>{text}</p> : null}
      {children ? <div className={styles.actions}>{children}</div> : null}
    </StateFrame>
  );
}
