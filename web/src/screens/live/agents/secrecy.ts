/**
 * What the screen may show of the reasoning of a side.
 *
 * Red's model may write its plan, its target or the fault it chose in its
 * reasoning: its answer sheet, which the rest of the screen keeps hidden
 * until the round is over (`selectRevealedAttack`). So Red's reasoning is
 * sealed until its round is finished, and the card reads it through
 * {@link selectShownText} only: before that, it gets nothing of the text, so
 * nothing of it can be rendered, put in an attribute or announced. The store
 * keeps receiving it.
 *
 * Blue's reasoning is never sealed.
 *
 * The same goes for Red's tool calls (its reconnaissance): while the round
 * is played the screen learns only that Red observes or acts, and when
 * (`selectSealedSteps`); what it called, with what and why, comes with the
 * end of the round (`selectShownToolCalls`).
 */
import { toolTag } from "../../../format/command.ts";
import {
  selectAgentText,
  selectAgentUsage,
  selectPhase,
  selectSinceCall,
  selectToolCalls,
  type LiveState,
  type ToolCallLive,
} from "../../../live/index.ts";
import type { RoundId, Side } from "../../../types/index.ts";

type Selector<T> = (state: LiveState) => T;

/**
 * Whether the reasoning of `side` in round `id` is sealed: Red's, until the
 * round is finished. A round whose phase was not received counts as being
 * played, as for the attack.
 */
export const selectReasoningSealed =
  (id: RoundId | null, side: Side): Selector<boolean> =>
  (state) =>
    side === "red" && selectPhase(id)(state) !== "finished";

/** The reasoning of `side` in round `id`, or `""` while it is sealed. */
export const selectShownText =
  (id: RoundId | null, side: Side): Selector<string> =>
  (state) =>
    selectReasoningSealed(id, side)(state)
      ? ""
      : selectAgentText(id, side)(state);

/**
 * Whether `side` wrote something in round `id` that is sealed. That it wrote
 * is no secret, its state line says so ("Thinking…"); what or how much it
 * wrote is not told here.
 *
 * The referee holds Red's text until the round is finished, so during the
 * round the screen receives none of it. A model call of the side
 * (`llm.usage`, public) tells that it wrote all the same.
 */
export const selectHasSealedText =
  (id: RoundId | null, side: Side): Selector<boolean> =>
  (state) =>
    selectReasoningSealed(id, side)(state) &&
    (selectAgentText(id, side)(state) !== "" ||
      (selectAgentUsage(id, side)(state)?.calls ?? 0) > 0);

const NO_CALLS: readonly ToolCallLive[] = [];

/**
 * The tool calls of `side` in round `id`, with their arguments, results,
 * reasons and outputs; none while the side is sealed. Red may observe the
 * very service it is about to attack: what it looks at, and why, would
 * give its attack away.
 */
export const selectShownToolCalls =
  (id: RoundId | null, side: Side): Selector<readonly ToolCallLive[]> =>
  (state) =>
    selectReasoningSealed(id, side)(state)
      ? NO_CALLS
      : selectToolCalls(id, side)(state);

/**
 * What may be said of the calls of a sealed side while its round is played:
 * for each call, when it was made, whether it observes or acts, and whether
 * it was refused, is running or is done. Nothing of its tool, arguments,
 * output or reason. One string, `seq|at|mode|status` per call joined with
 * `;`, so that a component re-renders only when one of these changes.
 * `""` when the side is not sealed or made no call.
 */
export const selectSealedSteps =
  (id: RoundId | null, side: Side): Selector<string> =>
  (state) => {
    if (!selectReasoningSealed(id, side)(state)) {
      return "";
    }
    return selectToolCalls(
      id,
      side,
    )(state)
      .map((entry) => {
        const mode = toolTag(entry.call.tool) === "action" ? "act" : "observe";
        let status = "done";
        if (entry.call.verdict.status === "refused") {
          status = "refused";
        } else if (entry.result === null) {
          status = "running";
        }
        return [entry.seq, entry.at, mode, status].join("|");
      })
      .join(";");
  };

/**
 * What `side` wrote since its latest call in round `id` (its current
 * thought), or `""` while it is sealed.
 */
export const selectShownThought =
  (id: RoundId | null, side: Side): Selector<string> =>
  (state) =>
    selectReasoningSealed(id, side)(state)
      ? ""
      : selectSinceCall(id, side)(state).trim();
