import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { Connection, ModelCatalogue } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { OptionGroup, type OptionItem } from "../../ui/OptionGroup.tsx";
import styles from "./ConnectionCard.module.css";
import { withConnection } from "./matchForm.ts";
import { useMatchForm } from "./matchFormContext.ts";
import { isAvailable } from "./models.ts";

const t = messages.newMatch.connection;

/**
 * The connections of the catalogue, in its order. One the referee cannot use
 * now stays listed, unavailable, with the reason.
 */
function connectionOptions(
  catalogue: ModelCatalogue,
): OptionItem<Connection>[] {
  return catalogue.connections
    .filter(({ connection }) => Object.hasOwn(t.modes, connection))
    .map(({ connection, available }) => ({
      value: connection,
      title: t.modes[connection].name,
      description: t.modes[connection].description,
      unavailable: available ? undefined : t.unavailable,
    }));
}

/**
 * Claude connection card (design/DESIGN.md §6.3, item 2): how the agents
 * reach Claude, with a note that explains the selected mode. The status next
 * to the title says whether the referee can use the selected connection now
 * (`available` in the catalogue).
 */
export function ConnectionCard() {
  const { form, update, catalogue } = useMatchForm();
  const titleId = useId();
  const connected = isAvailable(catalogue, form.connection);

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <p className={styles.status}>
          <span
            className={classNames(
              styles.statusDot,
              connected ? `ca-live ${styles.connected}` : styles.notConnected,
            )}
            aria-hidden="true"
          />
          {connected ? t.status.connected : t.status.notConnected}
        </p>
      </div>
      <OptionGroup
        className={styles.options}
        labelledBy={titleId}
        layout="cards"
        options={connectionOptions(catalogue)}
        value={form.connection}
        onChange={(mode) => update((current) => withConnection(current, mode))}
      />
      <p className={styles.note} aria-live="polite">
        {t.modes[form.connection].note}
      </p>
    </Card>
  );
}
