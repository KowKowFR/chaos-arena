import { classNames } from "./classNames.ts";
import { StateButton } from "./StateButton.tsx";
import type { StateAction } from "./stateProps.ts";
import styles from "./states.module.css";

interface StaleNoticeProps {
  /** Why the data is old and since when. */
  text: string;
  /** Usually trying again. */
  action?: StateAction;
  className?: string;
}

/**
 * Shown above data that is still on screen but could not be refreshed. A
 * polite live region: the data remains usable, so nothing is interrupted.
 */
export function StaleNotice({ text, action, className }: StaleNoticeProps) {
  return (
    <div className={classNames(styles.notice, className)}>
      <p role="status" className={styles.noticeText}>
        {text}
      </p>
      {action ? <StateButton {...action} /> : null}
    </div>
  );
}
