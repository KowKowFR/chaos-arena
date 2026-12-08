/**
 * The verdict pill of the step card (design/reference/05-replay.dc.html):
 * what the referee made of the step, green when it went through, red when
 * it was refused, failed or cost Blue.
 *
 * Points are not in it: the log gives the score after each step, not what a
 * step cost, since points also move with time between steps
 * (docs/read-api.md, `score`).
 */
import { messages } from "../../i18n/index.ts";
import type { RoundStep } from "../../types/index.ts";
import { plain } from "./labels.ts";
import { gradedDiagnosis } from "./steps.ts";

const t = messages.replay.verdicts;

/** `good` is green, `bad` red, `neutral` grey. */
export type VerdictTone = "good" | "bad" | "neutral";

export type Verdict = { label: string; tone: VerdictTone };

/** What the verdict needs to know of the round around the step. */
export type RoundState = {
  /** The round is finished: a call without a result will not get one. */
  over: boolean;
  /** `round.winner` of the summary: `"red"`, `"blue"` or `null`. */
  winner: unknown;
};

function gradeVerdict(grade: unknown): Verdict {
  switch (grade) {
    case "correct":
      return { label: t.grades.correct, tone: "good" };
    case "partial":
      return { label: t.grades.partial, tone: "bad" };
    case "wrong":
      return { label: t.grades.wrong, tone: "bad" };
    default:
      return { label: t.graded(plain(grade)), tone: "neutral" };
  }
}

/**
 * The verdict of `step`:
 *
 * | Step | Verdict |
 * | --- | --- |
 * | `attack` | Applied (green): the log only holds an attack that was applied |
 * | call refused by the referee | Refused (red) |
 * | action counted as useless | Useless action (red) |
 * | call without a result | Waiting for the result while the round is played, else No result (grey) |
 * | call that failed to run | Failed (red) |
 * | diagnosis | Correct (green), Partial or Wrong diagnosis (red), from its grade |
 * | any other call | Allowed (green) |
 * | `finished` | Won by Blue (green), Lost by Blue (red) or No winner (grey), from the winner |
 */
export function stepVerdict(step: RoundStep, round: RoundState): Verdict {
  switch (step.type) {
    case "attack":
      return { label: t.applied, tone: "good" };
    case "tool_call": {
      if (step.call.verdict.status === "refused") {
        return { label: t.refused, tone: "bad" };
      }
      if (step.useless) {
        return { label: t.useless, tone: "bad" };
      }
      const { result } = step;
      if (result === null) {
        return round.over
          ? { label: t.noResult, tone: "neutral" }
          : { label: t.running, tone: "neutral" };
      }
      if (result.is_error === true) {
        return { label: t.failed, tone: "bad" };
      }
      const graded = gradedDiagnosis(result);
      if (graded !== null) {
        return gradeVerdict(graded.outcome);
      }
      return { label: t.allowed, tone: "good" };
    }
    case "finished":
      switch (round.winner) {
        case "blue":
          return { label: t.won, tone: "good" };
        case "red":
          return { label: t.lost, tone: "bad" };
        default:
          return { label: t.noWinner, tone: "neutral" };
      }
  }
}
