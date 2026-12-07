import { messages } from "../i18n/index.ts";
import styles from "./ClusterStatusCard.module.css";

/**
 * Cluster status card of the sidebar footer.
 *
 * PLACEHOLDER: the content is static sample text, not the state of the
 * cluster, which is why it carries the "Sample data" badge. The live event
 * store (M5-04) replaces it with real data and removes the badge.
 */
export function ClusterStatusCard() {
  return (
    <div className={styles.card}>
      <p className={styles.title}>
        <span className={styles.dot} aria-hidden="true" />
        {messages.cluster.ready}
      </p>
      <p className={styles.detail}>{messages.cluster.detail}</p>
      <span className={styles.sample}>{messages.cluster.sample}</span>
    </div>
  );
}
