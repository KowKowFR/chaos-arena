import { Link } from "react-router";
import { messages } from "../../i18n/index.ts";
import { paths } from "../../routing/paths.ts";
import type { MatchupStatus } from "./matchups.ts";
import styles from "./MatchupStatusNotes.module.css";

const t = messages.results.status;

function sentenceOf({ status, label, finished, total, reason }: MatchupStatus) {
  if (status === "running") {
    return t.running(label, finished, total);
  }
  return reason === null || reason === ""
    ? t.stopped(label, finished, total)
    : t.stoppedBecause(label, finished, total, reason);
}

/**
 * What a tab says about its matchups that are not finished: a running one
 * still moves (its numbers count finished rounds only, and the API layer
 * refreshes them while it runs), a stopped one will stay incomplete.
 */
export function MatchupStatusNotes({
  statuses,
}: {
  statuses: readonly MatchupStatus[];
}) {
  if (statuses.length === 0) {
    return null;
  }
  return (
    <ul className={styles.notes} role="list">
      {statuses.map((status) => (
        <li key={status.id} className={styles.note}>
          {status.status === "running" && (
            <span className={`ca-live ${styles.dot}`} aria-hidden="true" />
          )}
          <span>{sentenceOf(status)}</span>
          {status.status === "running" && (
            <Link className={styles.link} to={paths.live}>
              {t.watchLive}
            </Link>
          )}
        </li>
      ))}
    </ul>
  );
}
