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
      text: "Rien n'a été écrit avant cette étape.",
    });
    expect(
      stepStatement({ ...callStep(10, "pods"), reasoning: " \n " }, sheet),
    ).toMatchObject({ kind: "none" });
  });

  it.each<[RoundOutcome, string]>([
    [
      "recovered",
      "Le diagnostic de Blue était correct et les SLO sont revenus au vert.",
    ],
    [
      "open_timed_out",
      "La cible n'a pas été calme à temps, donc aucune attaque n'a été appliquée.",
    ],
    ["attack_timed_out", "Red n'a appliqué aucune attaque à temps."],
    [
      "in_progress_timed_out",
      "Le temps s'est écoulé avant que Blue ne rende un diagnostic correct.",
    ],
    [
      "recovering_timed_out",
      "Le diagnostic de Blue était correct, mais les SLO sont restés au rouge jusqu'à la fin.",
    ],
    [
      "stopped",
      "Le tournoi a été arrêté pendant cette manche : elle s'est terminée là, sans vainqueur, et sa panne a été retirée.",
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
      text: "Le temps s'est écoulé avant que Blue ne rende un diagnostic correct. Le corrigé de Red : Perte de paquets sur notifier.",
    });
  });

  it("says the round is over for an outcome it does not know", () => {
    const step = { ...finishedStep(300, "recovered"), outcome: "paused" };

    expect(stepStatement(step as never, { kind: "", target: "tasks" })).toEqual(
      { kind: "ruling", text: "La manche est terminée." },
    );
  });
});
