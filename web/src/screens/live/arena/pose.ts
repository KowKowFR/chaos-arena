/**
 * What each hacker of the arena does, from what the live stream says of its
 * side: activity only, never what the side wrote or which fault Red chose.
 *
 * The rules are checked in this order:
 *
 * | Side | When                                                      | Pose     |
 * | ---- | --------------------------------------------------------- | -------- |
 * | both | stream not open (and no sample round), or no round        | `idle`   |
 * | both | round finished, won by the side                           | `cheer`  |
 * | both | round finished, won by the other side                     | `slump`  |
 * | both | round finished without a winner                           | `idle`   |
 * | both | something of the side just arrived (`activity.ts`)        | `typing` |
 * | Red  | its turn (`attack`), attack not applied yet               | `typing` |
 * | Blue | fault active (`in_progress`) and Blue has started         | `typing` |
 * | both | otherwise                                                 | `idle`   |
 *
 * Red types while it prepares its attack: its turn, its model calls and its
 * text, of which the scene only learns that they happen. Blue types through
 * its investigation and its repair, and on each of its tool calls, results,
 * model calls and texts.
 */
import type { Phase, Side } from "../../../types/index.ts";

export type HeroPose = "idle" | "typing" | "cheer" | "slump";

export type PoseInput = {
  side: Side;
  /**
   * Whether what the store holds is current: the stream is open, or the
   * sample round is played in the browser.
   */
  live: boolean;
  /** Whether the stream has named a round. */
  hasRound: boolean;
  /** Phase of the round; `null` when it was not received. */
  phase: Phase | null;
  /** Winner of the round, once it is finished. */
  winner: Side | null;
  /** Whether Red's attack was applied (public: the attack marker). */
  attacked: boolean;
  /**
   * Whether something of the side arrived a moment ago: text, a model call,
   * a tool call or its result, Red's attack.
   */
  active: boolean;
  /**
   * Whether anything was received from the side in the round: text, a model
   * call or a tool call.
   */
  started: boolean;
};

/** The pose of `input.side`. */
export function heroPose(input: PoseInput): HeroPose {
  if (!input.live || !input.hasRound) {
    return "idle";
  }
  if (input.phase === "finished") {
    if (input.winner === null) {
      return "idle";
    }
    return input.winner === input.side ? "cheer" : "slump";
  }
  if (input.active) {
    return "typing";
  }
  if (input.side === "red") {
    return input.phase === "attack" && !input.attacked ? "typing" : "idle";
  }
  return input.phase === "in_progress" && input.started ? "typing" : "idle";
}
