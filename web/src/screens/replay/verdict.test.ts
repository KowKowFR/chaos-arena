import { describe, expect, it } from "vitest";
import {
  LOST,
  attackStep,
  callStep,
  declareStep,
  finishedStep,
} from "./fixtures.ts";
import { readSteps } from "./steps.ts";
import { stepVerdict } from "./verdict.ts";

const over = { over: true, winner: "red" };
const playing = { over: false, winner: null };

describe("stepVerdict", () => {
  it("rules on each step of the sample round", () => {
    expect(
      readSteps(LOST.steps).map((step) => stepVerdict(step, over)),
    ).toEqual([
      { label: "Appliquée", tone: "good" },
      { label: "Autorisé", tone: "good" },
      { label: "Action inutile", tone: "bad" },
      { label: "Diagnostic partiel", tone: "bad" },
      { label: "Diagnostic faux", tone: "bad" },
      { label: "Perdue par Blue", tone: "bad" },
    ]);
  });

  it("calls an applied attack applied", () => {
    expect(stepVerdict(attackStep(4), over)).toEqual({
      label: "Appliquée",
      tone: "good",
    });
  });

  it("calls a refused call refused, before anything else", () => {
    const refused = {
      ...callStep(10, "scale"),
      call: {
        ...callStep(10, "scale").call,
        verdict: {
          status: "refused" as const,
          reason: "out_of_bounds" as const,
          message: "replicas must be between 1 and 5",
        },
      },
      result: null,
    };

    expect(stepVerdict(refused, over)).toEqual({
      label: "Refusé",
      tone: "bad",
    });
    expect(stepVerdict(refused, playing)).toEqual({
      label: "Refusé",
      tone: "bad",
    });
  });

  it("says a call without a result is waiting while the round is played", () => {
    const pending = { ...callStep(10, "pods"), result: null };

    expect(stepVerdict(pending, playing)).toEqual({
      label: "En attente du résultat",
      tone: "neutral",
    });
    expect(stepVerdict(pending, over)).toEqual({
      label: "Aucun résultat",
      tone: "neutral",
    });
  });

  it("says a call that failed to run failed", () => {
    const failed = callStep(10, "promql", { query: "up" });
    failed.result = { ...failed.result!, is_error: true, output: "timeout" };

    expect(stepVerdict(failed, over)).toEqual({ label: "Échec", tone: "bad" });
  });

  it("calls a useless action useless", () => {
    expect(
      stepVerdict(
        callStep(10, "restart", { service: "tasks" }, { useless: true }),
        over,
      ),
    ).toEqual({ label: "Action inutile", tone: "bad" });
  });

  it.each([
    ["correct", { label: "Diagnostic correct", tone: "good" }],
    ["partial", { label: "Diagnostic partiel", tone: "bad" }],
    ["wrong", { label: "Diagnostic faux", tone: "bad" }],
  ] as const)("grades a %s diagnosis", (outcome, verdict) => {
    expect(stepVerdict(declareStep(20, { outcome }), over)).toEqual(verdict);
  });

  it("shows a grade it does not know as it came", () => {
    const step = declareStep(20, { outcome: "correct" });
    step.result!.diagnosis = {
      ...step.result!.diagnosis!,
      outcome: "almost" as never,
    };

    expect(stepVerdict(step, over)).toEqual({
      label: "Diagnostic : almost",
      tone: "neutral",
    });
  });

  it("calls any other call allowed", () => {
    expect(
      stepVerdict(callStep(10, "logs", { service: "tasks" }), over),
    ).toEqual({
      label: "Autorisé",
      tone: "good",
    });
  });

  it.each([
    ["blue", { label: "Gagnée par Blue", tone: "good" }],
    ["red", { label: "Perdue par Blue", tone: "bad" }],
    [null, { label: "Sans vainqueur", tone: "neutral" }],
  ] as const)("ends a round won by %s", (winner, verdict) => {
    expect(
      stepVerdict(finishedStep(300, "recovered"), { over: true, winner }),
    ).toEqual(verdict);
  });
});
