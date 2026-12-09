import { describe, expect, it } from "vitest";
import type { RoundOutcome } from "../../types/index.ts";
import { LOST, callStep, finishedStep } from "./fixtures.ts";
import { stepStatement } from "./statement.ts";

const sheet = LOST.summary.attack;

describe("stepStatement", () => {
  it("is the reasoning of the agent, as it wrote it", () => {
    const step = {
      ...callStep(10, "pods"),
      reasoning: "  The p95 is high.\n\nWhich service is slow?  ",
    };

    expect(stepStatement(step, sheet)).toEqual({
      kind: "reasoning",
      text: "The p95 is high.\n\nWhich service is slow?",
    });
  });

  it("keeps markup as text and escapes what could hide text", () => {
    const step = {
      ...callStep(10, "pods"),
      reasoning: "<img src=x onerror=alert(1)> **bold** ‮done",
    };

    expect(stepStatement(step, sheet).text).toBe(
      "<img src=x onerror=alert(1)> **bold** \\u{202e}done",
    );
  });

  it("says that nothing was written before a step", () => {
    expect(stepStatement(callStep(10, "pods"), sheet)).toEqual({
      kind: "none",
      text: "Nothing was written before this step.",
    });
    expect(
      stepStatement({ ...callStep(10, "pods"), reasoning: " \n " }, sheet),
    ).toMatchObject({ kind: "none" });
  });

  it.each<[RoundOutcome, string]>([
    [
      "recovered",
      "Blue's diagnosis was correct and the SLOs came back to green.",
    ],
    [
      "open_timed_out",
      "The target was not calm in time, so no attack was applied.",
    ],
    ["attack_timed_out", "Red applied no attack in time."],
    [
      "in_progress_timed_out",
      "Time ran out before Blue gave a correct diagnosis.",
    ],
    [
      "recovering_timed_out",
      "Blue's diagnosis was correct, but the SLOs stayed red until the end.",
    ],
    [
      "stopped",
      "The tournament was stopped while this round was played: the round ended there, without a winner, and its fault was removed.",
    ],
  ])("states the ruling of a round that ended %s", (outcome, ruling) => {
    expect(stepStatement(finishedStep(300, outcome), null)).toEqual({
      kind: "ruling",
      text: ruling,
    });
  });

  it("reveals Red's answer sheet at the end of the round", () => {
    expect(
      stepStatement(finishedStep(364, "in_progress_timed_out"), sheet),
    ).toEqual({
      kind: "ruling",
      text: "Time ran out before Blue gave a correct diagnosis. Red's answer sheet: Packet loss on notifier.",
    });
  });

  it("says the round is over for an outcome it does not know", () => {
    const step = { ...finishedStep(300, "recovered"), outcome: "paused" };

    expect(stepStatement(step as never, { kind: "", target: "tasks" })).toEqual(
      { kind: "ruling", text: "The round is over." },
    );
  });
});
