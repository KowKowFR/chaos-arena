import { describe, expect, it } from "vitest";
import type { Phase } from "../../../types/index.ts";
import { attackStage, type AttackStage } from "./attack.ts";

describe("attackStage", () => {
  it.each<[boolean, Phase | null, boolean, AttackStage]>([
    [false, null, false, "none"],
    [true, null, false, "pending"],
    [true, "open", false, "pending"],
    [true, "attack", false, "pending"],
    [true, "attack", true, "masked"],
    [true, "in_progress", true, "masked"],
    // The event of the attack was lost: the phase says it happened.
    [true, "in_progress", false, "masked"],
    [true, "recovering", false, "masked"],
    [true, null, true, "masked"],
    [true, "finished", true, "over"],
    [true, "finished", false, "over"],
  ])(
    "round %s, phase %s, attack reported %s: %s",
    (hasRound, phase, attacked, stage) => {
      expect(attackStage(hasRound, phase, attacked)).toBe(stage);
    },
  );
});
