import { useId, useState, type CSSProperties } from "react";
import { messages } from "../../../i18n/index.ts";
import { selectCurrentRoundId, useLive } from "../../../live/index.ts";
import { Card } from "../../../ui/Card.tsx";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { timingText } from "../../../rules/timing.ts";
import { AnswerSheet } from "./AnswerSheet.tsx";
import {
  createRoundSummariesSelector,
  roundCells,
  roundsWon,
} from "./roundsStrip.ts";
import styles from "./RoundsStrip.module.css";

const t = messages.live.rounds;

/** Columns of the mockup: the tournament it shows has twenty rounds. */
const MIN_COLUMNS = 20;

/**
 * The rounds strip (design/DESIGN.md §6.4, item 7): one cell per round,
 * colored by winner, the round in flight pulsing, and Red's answer sheet.
 *
 * The strip only knows the rounds of the live store (`roundsStrip.ts`): it
 * stops at the current round, since the number of rounds of the tournament
 * is not in the stream, and the rounds played before the ones the store
 * holds are outlined as "result not loaded". Showing all of them, colored,
 * takes the results of the tournament from the API.
 */
export function RoundsStrip() {
  const titleId = useId();
  const roundId = useLive(selectCurrentRoundId);
  const [selectSummaries] = useState(createRoundSummariesSelector);
  const cells = roundCells(useLive(selectSummaries));
  const won = roundsWon(cells);
  const columns = { "--strip-columns": Math.max(MIN_COLUMNS, cells.length) };

  return (
    <Card as="section" className={styles.strip} aria-labelledby={titleId}>
      <h2 id={titleId} className={styles.title}>
        {t.title}
        {won !== null && (
          <>
            {" "}
            <span className={styles.tally}>· {t.tally(won.blue, won.red)}</span>
          </>
        )}
      </h2>
      {cells.length === 0 ? (
        <p className={styles.empty}>{t.empty}</p>
      ) : (
        <ol
          className={styles.cells}
          style={columns as CSSProperties}
          // `list-style: none` makes some screen readers forget it is a list.
          role="list"
        >
          {cells.map(({ number, state, attackMs, defenceMs, winner }) => {
            const times = timingText({
              attackMs: attackMs ?? null,
              defenceMs: defenceMs ?? null,
              limitMs: null,
              winner: winner ?? null,
            });
            const label =
              t.cell(number, t.states[state]) + (times ? ` — ${times}` : "");
            return (
              <li
                key={number}
                className={classNames(
                  styles.cell,
                  styles[state],
                  state === "playing" && "ca-live",
                )}
                title={label}
                aria-current={state === "playing" ? "step" : undefined}
              >
                <VisuallyHidden>{label}</VisuallyHidden>
              </li>
            );
          })}
        </ol>
      )}
      {roundId !== null && <AnswerSheet roundId={roundId} />}
    </Card>
  );
}
