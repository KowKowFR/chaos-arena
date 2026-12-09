import { useId } from "react";
import { messages } from "../../i18n/index.ts";
import type { RoundPlayers, Score, Side } from "../../types/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { SideChip } from "../../ui/SideChip.tsx";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import { analysisParagraphs } from "./analysis.ts";
import { BulbIcon } from "./icons.tsx";
import { barWidth, formatPoints } from "./scores.ts";
import styles from "./SideCards.module.css";

const SIDES = ["red", "blue"] as const;

interface PointsCardProps {
  /** The score of the round right after the step on screen. */
  score: Score;
  /** What fills a bar (`scoreScale`), the same for every step. */
  scale: number;
  /**
   * Who played each side of the round, as the referee recorded it; `null`
   * for a round recorded before it did, which shows no player.
   */
  players?: RoundPlayers | null;
}

/** The player of `side` in words: its model, or the baseline. */
function playerName(players: RoundPlayers, side: Side): string {
  const t = messages.replay.points;
  const player = players[side];
  return player.kind === "ai" ? player.model : t.baseline[side];
}

/**
 * "Points at this step" (design/DESIGN.md §6.6): the score of each side
 * after the step, with a bar that moves from one step to the next, and the
 * model that played the side: in a match that swaps roles, the two models
 * change sides every round.
 */
export function PointsCard({ score, scale, players = null }: PointsCardProps) {
  const t = messages.replay.points;
  const titleId = useId();
  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h2 id={titleId} className={styles.title}>
        {t.title}
      </h2>
      <ul role="list" className={styles.points}>
        {SIDES.map((side) => (
          <li key={side}>
            <div className={styles.row}>
              <span className={styles.side}>
                <SideChip side={side} />
                {t[side]}
                {players !== null && (
                  <span className={styles.player}>
                    <VisuallyHidden>{t.playedBy}</VisuallyHidden>
                    {playerName(players, side)}
                  </span>
                )}
              </span>
              <span className={styles.value}>{formatPoints(score[side])}</span>
            </div>
            {/* Decorative: the number says the same. */}
            <div className={styles.track} aria-hidden="true">
              <div
                className={classNames(styles.fill, styles[side])}
                style={{ width: barWidth(score[side], scale) }}
              />
            </div>
          </li>
        ))}
      </ul>
    </Card>
  );
}

interface AnalysisCardProps {
  /** `RoundLog.analysis`: `null` until something records one. */
  analysis: string | null;
  /** The round is being played, which is why there is none. */
  running: boolean;
}

/**
 * "Analysis" (design/DESIGN.md §6.6): what went wrong and how to fix it,
 * as the log gives it. Nothing writes one yet (docs/read-api.md, open
 * point 19): until then the card says so, and makes none up.
 *
 * The mockup's analysis is two paragraphs, what went wrong, then the fix of
 * the prompt in the text color. The log only separates paragraphs, so the
 * last one is in the text color when there are several.
 */
export function AnalysisCard({ analysis, running }: AnalysisCardProps) {
  const t = messages.replay.analysis;
  const titleId = useId();
  const paragraphs =
    typeof analysis === "string" ? analysisParagraphs(analysis) : [];
  const last = paragraphs.length - 1;
  return (
    <Card as="section" aria-labelledby={titleId} className={styles.card}>
      <h2 id={titleId} className={classNames(styles.title, styles.withIcon)}>
        <BulbIcon className={styles.bulb} />
        {t.title}
      </h2>
      {paragraphs.length === 0 ? (
        <p className={styles.paragraph}>{running ? t.running : t.none}</p>
      ) : (
        paragraphs.map((paragraph, index) => (
          <p
            key={index}
            className={classNames(
              styles.paragraph,
              index === last && last > 0 && styles.fix,
            )}
          >
            {paragraph}
          </p>
        ))
      )}
    </Card>
  );
}
