import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import { Badge } from "../../ui/Badge.tsx";
import { Card } from "../../ui/Card.tsx";
import { OptionGroup } from "../../ui/OptionGroup.tsx";
import styles from "./ConnectionCard.module.css";
import { connectionModes, withConnection } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";

const t = messages.newMatch.connection;

const modeOptions = connectionModes.map((mode) => ({
  value: mode,
  title: t.modes[mode].name,
  description: t.modes[mode].description,
}));

/**
 * Claude connection card (design/DESIGN.md §6.3, item 2): how the agents
 * reach Claude, with a note that explains the selected mode.
 *
 * PLACEHOLDER: the "Account connected" status is static text, not the state
 * of an account, which is why it carries the "Sample data" badge. Nothing
 * reports the connection yet; replace it with real data when the API does.
 */
export function ConnectionCard() {
  const { form, update } = useMatchForm();
  const titleId = useId();

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <p className={styles.status}>
          <span className={`ca-live ${styles.statusDot}`} aria-hidden="true" />
          {t.status}
          <Badge tone="amber">{t.sample}</Badge>
        </p>
      </div>
      <OptionGroup
        className={styles.options}
        labelledBy={titleId}
        layout="cards"
        options={modeOptions}
        value={form.connection}
        onChange={(mode) => update((current) => withConnection(current, mode))}
      />
      <p className={styles.note} aria-live="polite">
        {t.modes[form.connection].note}
      </p>
    </Card>
  );
}
