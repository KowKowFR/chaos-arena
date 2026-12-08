import type { StateVariant } from "./stateProps.ts";
import { StateFrame } from "./StateFrame.tsx";
import styles from "./states.module.css";

interface LoadingStateProps {
  /** What is going on, as a sentence: "Loading the results…". */
  label: string;
  variant?: StateVariant;
  className?: string;
}

/**
 * Shown in place of data that is being fetched. A polite live region
 * (`role="status"`): a screen reader says the label without interrupting,
 * and again when it changes.
 */
export function LoadingState({
  label,
  variant = "panel",
  className,
}: LoadingStateProps) {
  return (
    <StateFrame variant={variant} className={className}>
      <div role="status" className={styles.loading}>
        <span className={styles.spinner} aria-hidden="true" />
        <span>{label}</span>
      </div>
    </StateFrame>
  );
}
