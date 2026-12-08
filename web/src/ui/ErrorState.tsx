import type { ReactNode } from "react";
import { StateButton } from "./StateButton.tsx";
import type {
  StateAction,
  StateTitleElement,
  StateVariant,
} from "./stateProps.ts";
import { StateFrame } from "./StateFrame.tsx";
import styles from "./states.module.css";

interface ErrorStateProps {
  /** What went wrong, in a few words. */
  title: string;
  /** What it means for the user, and what can be done. */
  text: string;
  /** What the other side said about it, quoted as it came. */
  quote?: string | null;
  /** Technical facts for whoever investigates, each on its own line. */
  details?: readonly string[];
  /** The way out, usually trying again. */
  action?: StateAction;
  /** Other ways out: links or buttons, after the action. */
  children?: ReactNode;
  titleAs?: StateTitleElement;
  variant?: StateVariant;
  className?: string;
}

/**
 * Shown in place of data that could not be fetched, or next to an action
 * that failed.
 *
 * The title, the text and the quote form an assertive live region
 * (`role="alert"`): a screen reader says them as soon as they appear. The
 * technical details and the buttons sit outside of it, so the details are
 * not read out unasked and a button label that changes ("Trying again…")
 * does not make the whole message be read again.
 */
export function ErrorState({
  title,
  text,
  quote,
  details = [],
  action,
  children,
  titleAs: Title = "h2",
  variant = "panel",
  className,
}: ErrorStateProps) {
  return (
    <StateFrame variant={variant} className={className}>
      <div role="alert" className={styles.message}>
        <Title className={styles.title}>{title}</Title>
        <p className={styles.text}>{text}</p>
        {quote ? <p className={styles.quote}>{quote}</p> : null}
      </div>
      {details.map((detail) => (
        <p key={detail} className={styles.detail}>
          {detail}
        </p>
      ))}
      {action || children ? (
        <div className={styles.actions}>
          {action ? <StateButton {...action} /> : null}
          {children}
        </div>
      ) : null}
    </StateFrame>
  );
}
