import { useRef, type KeyboardEvent } from "react";
import { messages } from "../../i18n/index.ts";
import { Card } from "../../ui/Card.tsx";
import { classNames } from "../../ui/classNames.ts";
import { VisuallyHidden } from "../../ui/VisuallyHidden.tsx";
import hidden from "../../ui/VisuallyHidden.module.css";
import { NextIcon, PauseIcon, PlayIcon, PreviousIcon } from "./icons.tsx";
import { actorLabel, formatClock } from "./labels.ts";
import styles from "./Player.module.css";
import { stepForKey } from "./player.ts";
import { percent } from "./scores.ts";
import type { ReplayStep } from "./steps.ts";
import type { ReplayPlayer } from "./useReplayPlayer.ts";

const t = messages.replay.player;

interface PlayerProps {
  steps: readonly ReplayStep[];
  /** The title of each step (`title.ts`), in the order of `steps`. */
  titles: readonly string[];
  player: ReplayPlayer;
  /** The end of the round clock, in milliseconds. */
  maxDurationMs: number;
  className?: string;
}

/**
 * The player card (design/DESIGN.md §6.6, design/reference/05-replay.dc.html):
 * previous, play and next, "Step n of N", the time of the step on the round
 * clock, a progress bar and one pill per step, colored by its actor once it
 * is on screen.
 *
 * Keyboard: the buttons are real buttons; anywhere in the card ← and → go to
 * the previous and the next step, Home and End to the first and the last.
 * The pills are one stop of the Tab order, the step on screen, and the
 * arrows move the focus along them. The live region says the step the reader
 * moved to, except when the focus did, and never while the replay plays.
 */
export function Player({
  steps,
  titles,
  player,
  maxDurationMs,
  className,
}: PlayerProps) {
  const listRef = useRef<HTMLOListElement>(null);
  const count = steps.length;
  const { index } = player;
  const step = steps[index];
  const time = formatClock(step?.offset_ms ?? 0);
  const limit = formatClock(maxDurationMs);
  // As in the mockup: the share of the steps played, this one included.
  const progress = count === 0 ? "0%" : percent((index + 1) / count);

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) {
      return;
    }
    const target = stepForKey(event.key, index, count);
    if (target === null) {
      return;
    }
    event.preventDefault();
    const list = listRef.current;
    const inList = list !== null && list.contains(event.target as Node);
    player.select(target, { announce: !inList });
    if (inList) {
      list.querySelectorAll("button")[target]?.focus();
    }
  }

  return (
    <Card
      as="section"
      aria-label={t.label}
      className={classNames(styles.card, className)}
      onKeyDown={onKeyDown}
    >
      <div className={styles.controls}>
        <button
          type="button"
          className={styles.stepButton}
          aria-label={t.previous}
          aria-disabled={index === 0 ? true : undefined}
          onClick={() => player.select(index - 1)}
        >
          <PreviousIcon />
        </button>
        <button
          type="button"
          className={styles.play}
          aria-label={t.play}
          aria-pressed={player.playing}
          onClick={player.togglePlay}
        >
          {player.playing ? <PauseIcon /> : <PlayIcon />}
        </button>
        <button
          type="button"
          className={styles.stepButton}
          aria-label={t.next}
          aria-disabled={index >= count - 1 ? true : undefined}
          onClick={() => player.select(index + 1)}
        >
          <NextIcon />
        </button>
        <span className={styles.counter}>
          {t.step} <span className={styles.position}>{index + 1}</span>{" "}
          {t.of(count)}
        </span>
        <span className={styles.clock}>
          <span aria-hidden="true">{t.clock(time, limit)}</span>
          <VisuallyHidden>{t.clockSpoken(time, limit)}</VisuallyHidden>
        </span>
      </div>

      {/* Decorative: "Step n of N" says the same. */}
      <div className={styles.track} aria-hidden="true">
        <div className={styles.fill} style={{ width: progress }} />
      </div>

      <ol
        ref={listRef}
        role="list"
        aria-label={t.steps}
        className={styles.pills}
      >
        {steps.map((item, position) => {
          const current = position === index;
          const at = formatClock(item.offset_ms);
          return (
            <li key={item.key}>
              <button
                type="button"
                tabIndex={current ? 0 : -1}
                aria-current={current ? "step" : undefined}
                aria-label={t.pill(
                  at,
                  actorLabel(item.actor),
                  titles[position] ?? "",
                )}
                className={classNames(
                  styles.pill,
                  position <= index && styles.reached,
                  current && styles.current,
                  current && styles[item.actor],
                )}
                onClick={() => player.select(position)}
              >
                {at}
              </button>
            </li>
          );
        })}
      </ol>

      <p role="status" className={hidden.hidden}>
        {player.announcement}
      </p>
    </Card>
  );
}
