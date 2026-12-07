import { messages } from "../../i18n/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import styles from "./shared.module.css";

/**
 * The amber "Sample data" badge (design/DESIGN.md §1, "Honest data"). Sits
 * on every block that shows values from sampleData.ts as if they were live.
 */
export function SampleBadge() {
  return (
    <Badge tone="amber" className={styles.sample}>
      {messages.home.sampleData}
    </Badge>
  );
}
