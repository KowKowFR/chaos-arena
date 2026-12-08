import type { Phase } from "../../../types/index.ts";

/**
 * What the card can say about Red's attack:
 * - `none`: there is no round;
 * - `pending`: Red has not attacked yet;
 * - `masked`: the attack was applied and is secret;
 * - `over`: the round is finished, the attack is no longer secret.
 */
export type AttackStage = "none" | "pending" | "masked" | "over";

/**
 * `attacked` is whether the stream reported the attack. A round that is
 * `in_progress` or `recovering` went through it even when that event was
 * lost.
 */
export function attackStage(
  hasRound: boolean,
  phase: Phase | null,
  attacked: boolean,
): AttackStage {
  if (!hasRound) {
    return "none";
  }
  if (phase === "finished") {
    return "over";
  }
  return attacked || phase === "in_progress" || phase === "recovering"
    ? "masked"
    : "pending";
}
