import { describe, expect, it } from "vitest";
import {
  LOST,
  RUNNING,
  attackStep,
  callStep,
  declareStep,
  finishedStep,
} from "./fixtures.ts";
import { gradedDiagnosis, isReadableStep, readSteps } from "./steps.ts";

describe("readSteps", () => {
  it("reads every step of the samples, in their order", () => {
    expect(readSteps(LOST.steps).map((step) => step.type)).toEqual([
      "attack",
      "tool_call",
      "tool_call",
      "tool_call",
      "tool_call",
      "finished",
    ]);
    expect(readSteps(RUNNING.steps)).toHaveLength(2);
  });

  it("keeps each step as it came, with a key", () => {
    const [attack] = readSteps(LOST.steps);

    expect(attack).toEqual({ ...LOST.steps[0], key: expect.any(String) });
  });

  it("skips a kind of step it does not know, as the contract asks", () => {
    const paused = { ...finishedStep(200, "recovered"), type: "paused" };

    const steps = readSteps([attackStep(4), paused, callStep(10, "pods")]);

    expect(steps.map((step) => step.type)).toEqual(["attack", "tool_call"]);
  });

  it.each([
    ["not an object", "step"],
    ["null", null],
    ["an array", []],
    ["no time", { ...callStep(10, "pods"), at: undefined }],
    ["a negative offset", { ...callStep(10, "pods"), offset_ms: -1 }],
    [
      "an offset that is not a number",
      { ...callStep(10, "pods"), offset_ms: "10" },
    ],
    ["an unknown actor", { ...callStep(10, "pods"), actor: "judge" }],
    ["no reasoning", { ...callStep(10, "pods"), reasoning: null }],
    ["no score", { ...callStep(10, "pods"), score: null }],
    ["a score without Blue", { ...callStep(10, "pods"), score: { red: 1 } }],
    ["an attack without attack", { ...attackStep(4), attack: null }],
    ["a call without call", { ...callStep(10, "pods"), call: null }],
    [
      "a call without tool",
      {
        ...callStep(10, "pods"),
        call: { ...callStep(10, "pods").call, tool: 3 },
      },
    ],
    [
      "a call with an unknown verdict",
      {
        ...callStep(10, "pods"),
        call: { ...callStep(10, "pods").call, verdict: { status: "deferred" } },
      },
    ],
    ["a result that is text", { ...callStep(10, "pods"), result: "ok" }],
    ["no useless flag", { ...callStep(10, "pods"), useless: undefined }],
    [
      "an end without outcome",
      { ...finishedStep(300, "recovered"), outcome: 1 },
    ],
  ])("skips a step with %s", (_, step) => {
    expect(isReadableStep(step)).toBe(false);
    expect(readSteps([step, callStep(20, "logs")])).toHaveLength(1);
  });

  it("keeps a call that has no result yet, and a refused one", () => {
    const pending = { ...callStep(10, "pods"), result: null };
    const refused = {
      ...callStep(11, "scale"),
      call: {
        ...callStep(11, "scale").call,
        verdict: {
          status: "refused" as const,
          reason: "out_of_bounds" as const,
          message: "replicas must be between 1 and 5",
        },
      },
      result: null,
    };

    expect(readSteps([pending, refused])).toHaveLength(2);
  });

  it("gives every step a key of its own, the same in every refresh", () => {
    const steps = readSteps(LOST.steps);
    const again = readSteps(structuredClone(LOST.steps));

    expect(new Set(steps.map((step) => step.key)).size).toBe(steps.length);
    expect(again.map((step) => step.key)).toEqual(
      steps.map((step) => step.key),
    );
  });

  it("keeps the key of a step when steps are added before it", () => {
    const blue = readSteps(LOST.steps.slice(1, 5));
    const finished = readSteps(LOST.steps);

    expect(finished.slice(1, 5).map((step) => step.key)).toEqual(
      blue.map((step) => step.key),
    );
  });

  it("tells apart two steps that look the same by their order", () => {
    const twin = callStep(10, "pods");

    const keys = readSteps([twin, twin]).map((step) => step.key);

    expect(keys[0]).not.toBe(keys[1]);
  });
});

describe("gradedDiagnosis", () => {
  it("is the grade of a diagnosis", () => {
    const step = declareStep(20, { outcome: "wrong" });

    expect(gradedDiagnosis(step.result)).toEqual(step.result?.diagnosis);
  });

  it("is nothing for another call, or a grade it cannot read", () => {
    expect(gradedDiagnosis(callStep(10, "pods").result)).toBeNull();
    expect(gradedDiagnosis(null)).toBeNull();
    expect(gradedDiagnosis({ diagnosis: {} })).toBeNull();
    expect(gradedDiagnosis({ diagnosis: { outcome: 2 } })).toBeNull();
  });
});
