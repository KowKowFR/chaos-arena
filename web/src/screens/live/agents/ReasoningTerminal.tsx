import { memo, useCallback, useLayoutEffect, useRef } from "react";
import { messages } from "../../../i18n/index.ts";
import { selectAttackedAt, selectPhase, useLive } from "../../../live/index.ts";
import { AnimatedText } from "../../../motion/AnimatedText.tsx";
import { useMotionGate } from "../../../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../../../motion/usePrefersReducedMotion.ts";
import type { RoundId, Side } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { attackStage, type AttackStage } from "./attack.ts";
import { AttackLines } from "./AttackLines.tsx";
import { sliceWhole } from "./reasoning.ts";
import { useReasoning } from "./reasoningFeed.ts";
import styles from "./ReasoningTerminal.module.css";

const t = messages.live.agents;

/** How far from its end the terminal may be and still count as at its end. */
const FOLLOW_SLACK_PX = 4;

/**
 * Keeps a scrolling element at its end, unless the spectator scrolled away
 * from it; scrolling back to the end resumes.
 *
 * Only the position of the scroll is read, when the component rendered or
 * the spectator scrolled: nothing measures the content.
 */
function useFollowEnd<T extends HTMLElement>() {
  const scroller = useRef<T>(null);
  const following = useRef(true);

  const onScroll = useCallback(() => {
    const node = scroller.current;
    if (node !== null) {
      following.current =
        node.scrollHeight - node.clientHeight - node.scrollTop <=
        FOLLOW_SLACK_PX;
    }
  }, []);

  // After every render: the component renders when its content changed.
  useLayoutEffect(() => {
    const node = scroller.current;
    if (node !== null && following.current) {
      node.scrollTop = node.scrollHeight;
    }
  });

  return { scroller, onScroll };
}

interface LineProps {
  text: string;
  /**
   * - `past`: typed in full, muted;
   * - `current`: being typed, or the last one typed;
   * - `upcoming`: received, not reached by the typing yet.
   */
  stage: "past" | "current" | "upcoming";
  /** Characters on screen, for the current line. */
  chars: number;
  side: Side;
  /** Whether the current line ends with the caret. */
  caret: boolean;
}

/**
 * One line of reasoning. Assistive technology reads the line as it was
 * received, whatever part of it is typed on screen.
 */
const Line = memo(function Line({
  text,
  stage,
  chars,
  side,
  caret,
}: LineProps) {
  if (stage === "past") {
    return <p className={classNames(styles.line, styles.past)}>{text}</p>;
  }
  return (
    <p
      className={classNames(styles.line, stage === "current" && styles.current)}
    >
      <AnimatedText label={text}>
        {stage === "current" && (
          <>
            <Prompt side={side} /> {sliceWhole(text, chars)}
            {caret && <Caret side={side} />}
          </>
        )}
      </AnimatedText>
    </p>
  );
});

function Prompt({ side }: { side: Side }) {
  return <span className={styles[`${side}Prompt`]}>›</span>;
}

/** Caret (design/DESIGN.md §4): a 7 x 14 px block blinking with `.ca-caret`. */
function Caret({ side }: { side: Side }) {
  return (
    <span
      className={classNames("ca-caret", styles.caret, styles[`${side}Caret`])}
    />
  );
}

interface ReasoningTerminalProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
  side: Side;
}

/**
 * The reasoning terminal of an agent card (design/DESIGN.md §6.4, item 2):
 * what the side writes, typed as it arrives, the earlier lines muted and the
 * current one ending with a caret. Red's starts with its attack.
 *
 * The terminal has a fixed height and stays at its end; a spectator who
 * scrolls up to read stays where they are until they scroll back down.
 *
 * It renders once per typing tick, and each tick only touches the line
 * being typed (`reasoning.ts`, `reasoningFeed.ts`). Under reduced motion,
 * off screen and in a hidden tab, text is shown as it arrives, not typed.
 *
 * For assistive technology the typing does not exist: the lines are read as
 * received, and a line is announced once, whole, when its line break
 * arrives (the last one when the round finishes).
 */
export function ReasoningTerminal({ roundId, side }: ReasoningTerminalProps) {
  const playing = useLive(
    (state) => roundId !== null && selectPhase(roundId)(state) !== "finished",
  );
  const attack: AttackStage = useLive((state) =>
    side === "red"
      ? attackStage(
          roundId !== null,
          selectPhase(roundId)(state),
          selectAttackedAt(roundId)(state) !== null,
        )
      : "none",
  );
  const reducedMotion = usePrefersReducedMotion();
  const { observe, running, state: motion } = useMotionGate<HTMLDivElement>();
  const reasoning = useReasoning(side, reducedMotion || !running);
  const { scroller, onScroll } = useFollowEnd<HTMLDivElement>();

  const { lines, cursor, chars } = reasoning;
  const spoken = playing ? lines.findLast((line) => line.closed) : lines.at(-1);
  let note: string | null = null;
  if (lines.length === 0) {
    note = playing ? t.terminal.empty : t.terminal.none;
    if (roundId === null) {
      note = t.terminal.noRound;
    }
  }

  return (
    <div className={styles.terminal} ref={observe} data-motion={motion}>
      {side === "red" && <AttackLines roundId={roundId} stage={attack} />}
      <div
        ref={scroller}
        className={styles.scroller}
        onScroll={onScroll}
        // Scrollable, so reachable and scrollable from the keyboard.
        tabIndex={0}
        role="group"
        aria-label={t.terminal.label[side]}
      >
        {reasoning.dropped && (
          <p className={classNames(styles.line, styles.note)}>
            {t.terminal.dropped}
          </p>
        )}
        {note !== null && (
          <p className={classNames(styles.line, styles.note)}>{note}</p>
        )}
        {lines.map((line, index) => {
          const current = index === cursor;
          return (
            <Line
              key={line.id}
              text={line.text}
              stage={current ? "current" : index < cursor ? "past" : "upcoming"}
              chars={current ? chars : 0}
              side={side}
              caret={current && playing}
            />
          );
        })}
        {lines.length === 0 && playing && (
          <p
            className={classNames(styles.line, styles.current)}
            aria-hidden="true"
          >
            <Prompt side={side} /> <Caret side={side} />
          </p>
        )}
      </div>
      <div aria-live="polite" aria-atomic="true">
        <VisuallyHidden>
          {spoken === undefined
            ? ""
            : t.terminal.announce(t.name[side], spoken.text)}
        </VisuallyHidden>
      </div>
    </div>
  );
}
