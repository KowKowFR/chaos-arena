import { messages } from "../../../i18n/index.ts";
import { selectTournamentScore, useLive } from "../../../live/index.ts";
import type { Side } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import styles from "./SideScore.module.css";

const t = messages.live.score;

/**
 * The scoreboard, one half per side: the running total of the tournament
 * (`score.updated`), which the mockup shows large at the top right of each
 * agent card. A dash until the first total arrives.
 *
 * It renders when the total of its side changes and at no other time.
 */
export function SideScore({ side }: { side: Side }) {
  const points = useLive(
    (state) => selectTournamentScore(state)?.[side] ?? null,
  );

  return (
    <p
      className={classNames(
        "tabular-nums",
        styles.score,
        points === null && styles.empty,
      )}
    >
      <VisuallyHidden>
        {t.label[side]}
        {messages.punctuation.colon}
      </VisuallyHidden>
      {points === null ? (
        <>
          <span aria-hidden="true">{t.empty}</span>
          <VisuallyHidden>{t.none}</VisuallyHidden>
        </>
      ) : (
        points
      )}
    </p>
  );
}
