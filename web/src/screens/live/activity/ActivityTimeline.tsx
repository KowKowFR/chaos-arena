import { useMemo, useState } from "react";
import { messages } from "../../../i18n/index.ts";
import {
  selectAgent,
  selectAllowedToolCalls,
  selectAttackedAt,
  selectConnectionStatus,
  selectIsIncomplete,
  selectOpenedAt,
  selectPhase,
  selectRefusedToolCalls,
  selectRevealedAttack,
  useLive,
  type LiveState,
} from "../../../live/index.ts";
import {
  faultsOf,
  isCombined,
  type Attack,
  type RoundId,
  type Side,
} from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import {
  selectReasoningSealed,
  selectSealedSteps,
  selectShownThought,
  selectShownToolCalls,
} from "../agents/secrecy.ts";
import { parseTime } from "../clock/roundClock.ts";
import { SAMPLE_TOURNAMENT } from "../demo/sampleRound.ts";
import { faultLabel, inline } from "../searches/labels.ts";
import { useAnnouncement } from "../searches/useAnnouncement.ts";
import { useStickToEnd } from "../searches/useStickToEnd.ts";
import styles from "./Activity.module.css";
import { buildSteps, parseSealedSteps } from "./steps.ts";
import { SealedStepItem, StepItem, StepTime } from "./StepItem.tsx";
import { entryClock } from "../searches/searchEntry.ts";

const t = messages.live.activity;
const sideName = messages.live.agents.name;

/**
 * Where the round on screen stands for the timeline:
 * - `none`: the stream has not named a round;
 * - `live`: the round is being played and its events are being received;
 * - `stale`: the round is being played, but the stream is disconnected;
 * - `over`: the round is finished.
 */
type Feed = "none" | "live" | "stale" | "over";

const selectIsSample =
  (id: RoundId | null) =>
  (state: LiveState): boolean =>
    id !== null && state.rounds[id]?.tournamentId === SAMPLE_TOURNAMENT;

function useFeed(roundId: RoundId | null): Feed {
  const phase = useLive(selectPhase(roundId));
  const connection = useLive(selectConnectionStatus);
  const sample = useLive(selectIsSample(roundId));
  if (roundId === null) {
    return "none";
  }
  if (phase === "finished") {
    return "over";
  }
  return sample || connection === "open" ? "live" : "stale";
}

interface TimelineProps {
  roundId: RoundId | null;
  side: Side;
}

/**
 * What Red attacked, in words: the fault and its target, or both of a
 * combined attack.
 */
function claimOf(attack: Attack): string {
  const t = messages.live.answerSheet;
  const [first, second] = faultsOf(attack).map((fault) =>
    t.attack(faultLabel(fault.kind), inline(fault.target, 40)),
  );
  return second === undefined ? first : t.combined(first, second);
}

/**
 * Red's attack, at the time it was applied: what it was and why once the
 * round is over, fixed blocks before. What the attack is comes from
 * `selectRevealedAttack` only, which answers nothing before the end.
 */
function AttackItem({
  roundId,
  at,
  openedAtMs,
}: {
  roundId: RoundId | null;
  at: string;
  openedAtMs: number | null;
}) {
  const attack = useLive(selectRevealedAttack(roundId));
  const over = useLive(selectPhase(roundId)) === "finished";

  return (
    <li className={classNames("ca-up", styles.step, styles.attack)}>
      <div className={styles.meta}>
        <StepTime at={at} clock={entryClock(at, openedAtMs)} />
        <span className={classNames(styles.tag, styles.declare)}>
          {messages.live.searches.tags.action}
        </span>
        <span className={styles.sealedTitle}>{t.attack.title}</span>
      </div>
      {attack === null ? (
        <p className={classNames(styles.commandLine, styles.masked)}>
          <span aria-hidden="true">
            {over ? messages.live.agents.attack.none : t.attack.masked}
          </span>
          {!over && <VisuallyHidden>{t.attack.maskedLabel}</VisuallyHidden>}
        </p>
      ) : (
        <div className={styles.revealed}>
          {faultsOf(attack).map((fault) => (
            <p key={fault.kind} className={styles.commandLine}>
              <span className={styles.prompt} aria-hidden="true">
                $
              </span>
              <code className={styles.command}>
                {messages.live.agents.attack.revealed(
                  inline(fault.kind, 40),
                  inline(fault.target, 40),
                  fault.intensity,
                )}
              </code>
            </p>
          ))}
          <p className={styles.claim}>{claimOf(attack)}</p>
          {isCombined(attack) && (
            <p className={styles.combined}>
              {messages.live.answerSheet.combinedLabel}
            </p>
          )}
          {attack.justification !== "" && (
            <p className={styles.reason}>
              <VisuallyHidden>
                {t.attack.why}
                {messages.punctuation.colon}
              </VisuallyHidden>
              <span className={styles.reasonText}>{attack.justification}</span>
            </p>
          )}
        </div>
      )}
    </li>
  );
}

/** The side's latest words, after its last step. */
function ThoughtItem({
  roundId,
  side,
  playing,
}: TimelineProps & { playing: boolean }) {
  const thought = useLive(selectShownThought(roundId, side));
  const sealed = useLive(selectReasoningSealed(roundId, side));
  // That Red is at work is no secret: it wrote, or its model answered.
  const started = useLive((state) => {
    const agent = selectAgent(roundId, side)(state);
    return agent !== null && (agent.text !== "" || agent.usage.calls > 0);
  });

  if (sealed) {
    if (!playing || !started) {
      return null;
    }
    return (
      <li className={classNames(styles.step, styles.thought)}>
        <div className={styles.meta}>
          <span className={styles.sealedTitle}>{t.sealed.thinking}</span>
        </div>
        <p className={classNames(styles.commandLine, styles.masked)}>
          <span aria-hidden="true">
            {t.sealed.masked}
            <span className={classNames("ca-caret", styles.caret)} />
          </span>
          <VisuallyHidden>{t.sealed.maskedLabel}</VisuallyHidden>
        </p>
      </li>
    );
  }
  if (thought === "") {
    return null;
  }
  return (
    <li className={classNames(styles.step, styles.thought)}>
      <div className={styles.meta}>
        <span className={styles.sealedTitle}>
          {playing ? t.thought.label : t.thought.latest}
        </span>
      </div>
      <p className={styles.reason}>
        <span className={styles.reasonText}>{thought}</span>
        {playing && (
          <span
            className={classNames("ca-caret", styles.caret)}
            aria-hidden="true"
          />
        )}
      </p>
    </li>
  );
}

/** One sentence per change for screen readers; for Red, only what is public. */
function useRedAnnouncement(roundId: RoundId | null): string {
  const attacked = useLive(
    (state) => selectAttackedAt(roundId)(state) !== null,
  );
  const [state, setState] = useState({ attacked, text: "" });
  if (state.attacked !== attacked) {
    setState({ attacked, text: attacked ? t.announce.redAttacked : "" });
  }
  return state.text;
}

/**
 * The timeline itself: one entry per step, oldest first, Red's attack at
 * its time, the latest thought last.
 */
function Timeline({ roundId, side }: TimelineProps) {
  const sealed = useLive(selectReasoningSealed(roundId, side));
  const tools = useLive(selectShownToolCalls(roundId, side));
  const sealedSteps = useLive(selectSealedSteps(roundId, side));
  const allowed = useLive(selectAllowedToolCalls(roundId, side));
  const refused = useLive(selectRefusedToolCalls(roundId, side));
  const incomplete = useLive(selectIsIncomplete(roundId));
  const openedAt = useLive(selectOpenedAt(roundId));
  const attackedAt = useLive(selectAttackedAt(roundId));
  const thought = useLive(selectShownThought(roundId, side));
  // That a sealed side is at work is no secret: it wrote, or its model
  // answered. Its masked thought stands for it.
  const sealedAtWork = useLive((state) => {
    const agent = selectAgent(roundId, side)(state);
    return (
      sealed && agent !== null && (agent.text !== "" || agent.usage.calls > 0)
    );
  });
  const feed = useFeed(roundId);
  const openedAtMs = parseTime(openedAt);
  const total = allowed + refused;
  const steps = useMemo(
    () => buildSteps(tools, openedAtMs, feed === "over"),
    [tools, openedAtMs, feed],
  );
  // Red while its round is played: when, and observing or acting.
  const masked = useMemo(
    () => parseSealedSteps(sealedSteps, openedAtMs),
    [sealedSteps, openedAtMs],
  );
  const { ref, away, unseen, onScroll, release, jumpToEnd } =
    useStickToEnd<HTMLDivElement>(
      [tools, sealedSteps, thought, attackedAt],
      total,
    );
  const blueSaid = useAnnouncement(side === "blue" ? tools : NO_TOOLS);
  const redSaid = useRedAnnouncement(side === "red" ? roundId : null);

  const shownCount = sealed ? masked.length : tools.length;
  const trimmed = total - shownCount;
  let note: string | null = null;
  if (trimmed > 0) {
    note = t.trimmed(trimmed);
  } else if (incomplete && feed !== "none") {
    note = t.incomplete;
  }

  const showAttack = side === "red" && attackedAt !== null;
  let empty: string | null = null;
  if (feed === "none") {
    empty = t.empty.noRound;
  } else if (
    total === 0 &&
    !showAttack &&
    thought === "" &&
    !(sealedAtWork && feed === "live")
  ) {
    empty =
      feed === "over"
        ? t.empty.none(sideName[side])
        : t.empty.notYet(sideName[side]);
  }

  // Red's attack goes before the first step that came after it.
  const attackMs = parseTime(attackedAt);
  const attackIndex = countBefore(sealed ? masked : steps, attackMs);
  const attackItem =
    showAttack && attackedAt !== null ? (
      <AttackItem
        key="attack"
        roundId={roundId}
        at={attackedAt}
        openedAtMs={openedAtMs}
      />
    ) : null;

  const items = sealed
    ? masked.map((step) => <SealedStepItem key={step.seq} step={step} />)
    : steps.map((step) => (
        <StepItem key={step.seq} step={step} side={side} onExpand={release} />
      ));
  if (attackItem !== null) {
    items.splice(attackIndex, 0, attackItem);
  }

  return (
    <div className={styles.frame}>
      <div
        ref={ref}
        className={styles.log}
        // A log, but silent: the region below says one short sentence per
        // change, never a whole output.
        role="log"
        aria-live="off"
        aria-label={t.log[side]}
        // Focusable, so that it can be scrolled from the keyboard.
        tabIndex={0}
        onScroll={onScroll}
      >
        {note !== null && <p className={styles.note}>{note}</p>}
        {empty !== null && <p className={styles.note}>{empty}</p>}
        {sealed && feed !== "none" && (
          <p className={styles.note}>{t.sealed.hidden}</p>
        )}
        <ol className={styles.steps} role="list">
          {items}
          {feed !== "none" && (
            <ThoughtItem
              roundId={roundId}
              side={side}
              playing={feed === "live"}
            />
          )}
        </ol>
        {feed === "stale" && <p className={styles.end}>{t.disconnected}</p>}
        {feed === "over" && <p className={styles.end}>{t.roundOver}</p>}
      </div>
      {away && (
        <button type="button" className={styles.jump} onClick={jumpToEnd}>
          {unseen > 0 ? t.jumpWithNew(unseen) : t.jump}
        </button>
      )}
      <div aria-live="polite" aria-atomic="true">
        {side === "blue" ? (
          <VisuallyHidden key={blueSaid.id}>{blueSaid.text}</VisuallyHidden>
        ) : (
          <VisuallyHidden>{redSaid}</VisuallyHidden>
        )}
      </div>
    </div>
  );
}

const NO_TOOLS: readonly never[] = [];

/** How many of `steps` happened at or before `ms`. */
function countBefore(
  steps: readonly { at: string }[],
  ms: number | null,
): number {
  if (ms === null) {
    return steps.length;
  }
  const index = steps.findIndex((step) => {
    const at = parseTime(step.at);
    return at !== null && at > ms;
  });
  return index === -1 ? steps.length : index;
}

/**
 * The activity timeline of an agent card (design/DESIGN.md §6.4, item 2):
 * every step of the side in the round on screen, as it happens. A step
 * shows the command as a command line, the reason the agent wrote before
 * it, the referee's verdict (allowed, refused and why, failed), what came
 * back (the first lines, the rest on demand), the points it moved and what
 * the thinking behind it cost. A declaration shows what was declared, the
 * evidence and the observations it rests on, and the grade.
 *
 * Red is sealed while its round is played (`agents/secrecy.ts`): its steps
 * say only when it observed or acted, its attack and thought are fixed
 * blocks. Everything is shown when the round is over.
 *
 * The timeline starts over with each round: it is keyed by the round.
 */
export function ActivityTimeline({ roundId, side }: TimelineProps) {
  const allowed = useLive(selectAllowedToolCalls(roundId, side));
  const refused = useLive(selectRefusedToolCalls(roundId, side));
  const live = useFeed(roundId) === "live";
  const total = allowed + refused;

  return (
    // Not a region of its own: the card is the region, and two landmarks
    // named "Activity" would say nothing.
    <div className={styles.activity}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t.title}</h3>
        <span className={styles.count}>
          {live && (
            <span
              className={classNames("ca-live", styles.dot, styles[side])}
              aria-hidden="true"
            />
          )}
          {t.steps(total)}
        </span>
      </div>
      <Timeline key={roundId ?? ""} roundId={roundId} side={side} />
    </div>
  );
}
