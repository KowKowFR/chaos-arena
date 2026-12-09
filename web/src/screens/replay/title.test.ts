import { describe, expect, it } from "vitest";
import type { RoundOutcome } from "../../types/index.ts";
import {
  LOST,
  attackStep,
  callStep,
  declareStep,
  finishedStep,
} from "./fixtures.ts";
import { readSteps } from "./steps.ts";
import { stepTitle } from "./title.ts";

describe("stepTitle", () => {
  it("names each step of the sample round", () => {
    expect(readSteps(LOST.steps).map(stepTitle)).toEqual([
      "Attaque · Perte de paquets sur notifier",
      "Requête Prometheus",
      "Redémarrage · tasks",
      "Diagnostic 1 · Perte de paquets sur tasks",
      "Diagnostic 2 · Latence réseau sur tasks",
      "Manche terminée · Pas de diagnostic correct à temps",
    ]);
  });

  it("names the attack by its fault and its target", () => {
    expect(
      stepTitle(attackStep(4, { kind: "cpu_stress", target: "gateway" })),
    ).toBe("Attaque · CPU saturé sur gateway");
  });

  it("names both faults of a combined attack", () => {
    const second = { kind: "http_error", target: "tasks", intensity: null };

    expect(
      stepTitle(
        attackStep(4, {
          kind: "cpu_stress",
          target: "notifier",
          second: second as never,
        }),
      ),
    ).toBe("Attaque · CPU saturé sur notifier + Réponses en erreur sur tasks");
  });

  it("calls an attack it cannot read an attack", () => {
    const step = { ...attackStep(4), attack: { kind: "", target: null } };

    expect(stepTitle(step as never)).toBe("Attaque");
  });

  it.each<[string, Record<string, string | number>, string]>([
    ["promql", { query: "up" }, "Requête Prometheus"],
    ["pods", { service: "notifier" }, "Pods · notifier"],
    ["pods", {}, "Pods"],
    ["logs", { service: "tasks", lines: 50 }, "Logs · tasks"],
    ["events", { service: "gateway" }, "Événements · gateway"],
    ["events", {}, "Événements"],
    [
      "describe",
      { kind: "pod", name: "tasks-7d9f" },
      "Description · pod tasks-7d9f",
    ],
    ["describe", { name: "tasks-7d9f" }, "Description · tasks-7d9f"],
    ["describe", {}, "Description"],
    [
      "rollout_history",
      { service: "tasks" },
      "Historique des rollouts · tasks",
    ],
    ["restart", { service: "tasks" }, "Redémarrage · tasks"],
    ["scale", { service: "tasks", replicas: 3 }, "Mise à l'échelle · tasks"],
    ["rollback", { service: "notifier" }, "Rollback · notifier"],
    [
      "set_memory_limit",
      { service: "tasks", limit_mib: 256 },
      "Limite mémoire · tasks",
    ],
  ])("names %s %j as %s", (tool, args, title) => {
    expect(stepTitle(callStep(10, tool, args))).toBe(title);
  });

  it("names a diagnosis by its attempt and what was declared", () => {
    expect(
      stepTitle(
        declareStep(20, {
          outcome: "correct",
          attempt: 3,
          diagnosis: { service: "notifier", kind: "network_latency" },
        }),
      ),
    ).toBe("Diagnostic 3 · Latence réseau sur notifier");
  });

  it("names a diagnosis that was not graded by what Blue sent", () => {
    const refused = {
      ...callStep(20, "declare", { service: "tasks", kind: "pod_kill" }),
      result: null,
    };

    expect(stepTitle(refused)).toBe("Diagnostic · Pod tué sur tasks");
    expect(stepTitle(callStep(21, "declare", { service: "tasks" }))).toBe(
      "Diagnostic",
    );
  });

  it("names a tool that is not in the catalogue as unknown", () => {
    expect(stepTitle(callStep(10, "exec", { cmd: "id" }))).toBe(
      "Outil inconnu · exec",
    );
  });

  it("leaves out a target it cannot read", () => {
    const junk = {
      ...callStep(10, "logs"),
      call: { ...callStep(10, "logs").call, args: [] },
    };

    expect(stepTitle(junk as never)).toBe("Logs");
    expect(stepTitle(callStep(10, "restart", { service: 7 }))).toBe(
      "Redémarrage",
    );
    expect(stepTitle(callStep(10, "restart", { service: "  " }))).toBe(
      "Redémarrage",
    );
  });

  it("prints values chosen by a model as plain text on one line", () => {
    expect(stepTitle(callStep(10, "restart", { service: "a\nb‮c" }))).toBe(
      "Redémarrage · a\\nb\\u{202e}c",
    );
    expect(
      stepTitle(callStep(10, "restart", { service: "<b>tasks</b>" })),
    ).toBe("Redémarrage · <b>tasks</b>");
    const long = stepTitle(callStep(10, "x".repeat(200)));
    expect(long.length).toBeLessThan(80);
    expect(long.endsWith("…")).toBe(true);
  });

  it.each<[RoundOutcome, string]>([
    ["recovered", "Manche terminée · Retour au vert"],
    ["open_timed_out", "Manche terminée · Cible jamais calme"],
    ["attack_timed_out", "Manche terminée · Pas d'attaque à temps"],
    [
      "in_progress_timed_out",
      "Manche terminée · Pas de diagnostic correct à temps",
    ],
    ["recovering_timed_out", "Manche terminée · SLO restés au rouge"],
  ])("names the end of a round that ended %s", (outcome, title) => {
    expect(stepTitle(finishedStep(300, outcome))).toBe(title);
  });

  it("names an outcome it does not know from its own name", () => {
    const step = {
      ...finishedStep(300, "recovered"),
      outcome: "referee_stopped",
    };

    expect(stepTitle(step as never)).toBe("Manche terminée · referee stopped");
  });
});
