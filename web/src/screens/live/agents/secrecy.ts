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
 */
import {
  selectAgentText,
  selectAgentUsage,
  selectPhase,
  type LiveState,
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
