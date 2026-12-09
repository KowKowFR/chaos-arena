import { messages } from "../../../i18n/index.ts";
import {
  selectPhase,
  selectRevealedAttack,
  useLive,
} from "../../../live/index.ts";
import { faultsOf, type RoundId } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import styles from "./RoundsStrip.module.css";

const t = messages.live.answerSheet;

/**
 * Red's answer sheet for the round on screen (design/DESIGN.md §6.4, item 7).
 *
 * While the round is played the chip holds a fixed word under a blur: the
 * attack is read through `selectRevealedAttack`, which answers nothing until
 * the round is finished, so it is neither rendered nor in the DOM. When the
 * round finishes the chip shows the fault and its target (both faults of a
 * combined attack), and the blur lifts.
 *
 * The "Reveal" button of the mockup lets a spectator look before the end.
 * The live store rules that out, so the button is shown disabled while the
 * sheet is secret and goes away once it is revealed.
 */
export function AnswerSheet({ roundId }: { roundId: RoundId }) {
  const finished = useLive(selectPhase(roundId)) === "finished";
  const attack = useLive(selectRevealedAttack(roundId));

  let content: string = t.hidden;
  if (attack !== null) {
    const [first, second] = faultsOf(attack).map((fault) =>
      t.attack(messages.live.faults[fault.kind], fault.target),
    );
    content = second === undefined ? first : t.combined(first, second);
  } else if (finished) {
    content = t.none;
  }

  return (
    <div className={styles.sheet}>
      <span className={styles.sheetLabel}>{t.label}</span>
      <span className={classNames(styles.chip, !finished && styles.masked)}>
        {content}
      </span>
      {!finished && (
        <>
          <button type="button" className={styles.reveal} disabled>
            {t.reveal}
          </button>
          <VisuallyHidden>{t.revealHint}</VisuallyHidden>
        </>
      )}
    </div>
  );
}
