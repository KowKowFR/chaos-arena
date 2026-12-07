import { useId } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectIsIncomplete,
  selectPhase,
  selectPhases,
  selectToolCalls,
  useLive,
} from "../../../live/index.ts";
import type { RoundId } from "../../../types/index.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { SEGMENTS, repairStarted, timelineStates } from "./phaseTimeline.ts";
import styles from "./PhaseTimeline.module.css";

const t = messages.live.timeline;

interface PhaseTimelineProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
}

/**
 * The six-segment phase timeline (design/DESIGN.md §6.4, item 1): Calm,
 * Attack, Detection, Repair, Back to green, Reveal.
 *
 * It renders when the phase of the round changes and when Blue moves from
 * Detection to Repair (`phaseTimeline.ts`), not on every tool call.
 *
 * For assistive technologies it is a list whose items say where each phase
 * stands, the current one is marked with `aria-current`, and the list is
 * described by one sentence naming the current phase.
 */
export function PhaseTimeline({ roundId }: PhaseTimelineProps) {
  const phase = useLive(selectPhase(roundId));
  const phases = useLive(selectPhases(roundId));
  const incomplete = useLive(selectIsIncomplete(roundId));
  const repair = useLive((state) =>
    repairStarted(selectToolCalls(roundId, "blue")(state)),
  );
  const summaryId = useId();

  const states = timelineStates({
    phase,
    entered: phases.map((entry) => entry.phase),
    repairStarted: repair,
    incomplete,
  });
  const current = states.indexOf("current");

  return (
    <>
      <ol
        className={styles.timeline}
        // `list-style: none` makes some screen readers forget it is a list.
        role="list"
        aria-label={t.label}
        aria-describedby={summaryId}
      >
        {SEGMENTS.map((segment, index) => (
          <li
            key={segment}
            className={styles[states[index]]}
            aria-current={index === current ? "step" : undefined}
          >
            <span className={styles.track} aria-hidden="true">
              <span className={styles.fill} />
            </span>
            <span className={styles.label} title={t.segments[segment]}>
              {t.segments[segment]}
              <VisuallyHidden>, {t.states[states[index]]}</VisuallyHidden>
            </span>
          </li>
        ))}
      </ol>
      <VisuallyHidden as="p" id={summaryId}>
        {current === -1
          ? t.none
          : t.current(
              t.segments[SEGMENTS[current]],
              current + 1,
              SEGMENTS.length,
            )}
      </VisuallyHidden>
    </>
  );
}
