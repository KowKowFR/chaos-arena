import { messages } from "../../../i18n/index.ts";
import { selectRevealedAttack, useLive } from "../../../live/index.ts";
import type { RoundId } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import type { AttackStage } from "./attack.ts";
import styles from "./ReasoningTerminal.module.css";

const t = messages.live.agents.attack;

interface AttackLinesProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
  /** `attackStage` (attack.ts) for the round. */
  stage: AttackStage;
}

/**
 * Red's attack, at the top of its terminal (design/DESIGN.md §6.4, item 2).
 *
 * While the round is played the line holds fixed blocks, the same for every
 * attack: what the attack is comes from `selectRevealedAttack`, which
 * answers nothing before the round is finished, so nothing derived from it
 * is rendered or in the DOM. When the round finishes the line shows the
 * attack and Red's reason for it, and they come out of a blur (§5). The
 * reason takes the place of the referee's verdict, so that the terminal,
 * whose height is fixed, keeps room for the reasoning under them.
 *
 * The intensity has no unit: the stream does not carry the one the fault
 * catalogue of the referee gives it.
 */
export function AttackLines({ roundId, stage }: AttackLinesProps) {
  const attack = useLive(selectRevealedAttack(roundId));

  if (stage === "none") {
    return null;
  }
  return (
    <dl className={styles.facts}>
      <div className={styles.fact}>
        <dt className={styles.key}>{t.key}</dt>
        {stage === "pending" && <dd>{t.pending}</dd>}
        {stage === "masked" && (
          <dd>
            <span aria-hidden="true">{t.masked}</span>
            <VisuallyHidden>{t.maskedLabel}</VisuallyHidden>
          </dd>
        )}
        {stage === "over" &&
          (attack === null ? (
            <dd>{t.none}</dd>
          ) : (
            <dd className={styles.revealed}>
              {t.revealed(attack.kind, attack.target, attack.intensity)}
            </dd>
          ))}
      </div>
      {stage === "masked" && (
        <div className={styles.fact}>
          <dt className={styles.key}>{t.refereeKey}</dt>
          <dd>{t.accepted}</dd>
        </div>
      )}
      {attack !== null && (
        <div className={styles.fact}>
          <dt className={styles.key}>{t.whyKey}</dt>
          <dd
            className={classNames(styles.revealed, styles.why)}
            title={attack.justification}
          >
            {attack.justification}
          </dd>
        </div>
      )}
    </dl>
  );
}
