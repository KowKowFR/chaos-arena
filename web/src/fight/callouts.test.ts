import { describe, expect, it } from "vitest";
import { defenceAdvice, type AdviceInput } from "./advice.ts";
import {
  callouts,
  callText,
  damageOf,
  latencyText,
  serviceOfArgs,
} from "./callouts.ts";
import { demoCallouts } from "./demo.ts";

const hurt = {
  gateway_error_rate: 0.1,
  gateway_latency_p95_ms: 2200,
  service_latency_p95_ms: {},
};
const attack = {
  kind: "network_latency" as const,
  target: "tasks" as const,
  intensity: 2000,
  justification: "",
};

describe("damageOf", () => {
  it("says what the SLO shows, nothing when it is green", () => {
    expect(damageOf(null)).toBeNull();
    expect(
      damageOf({ ...hurt, gateway_error_rate: 0, gateway_latency_p95_ms: 70 }),
    ).toBeNull();
    expect(damageOf(hurt)).toBe("Dégâts : réponses en 2,2 s · 10 % d'erreurs");
  });

  it("writes short latencies in milliseconds", () => {
    expect(latencyText(480.4)).toBe("480 ms");
    expect(latencyText(1000)).toBe("1 s");
  });
});

describe("Blue's calls", () => {
  it("names the service and the action in plain words", () => {
    expect(serviceOfArgs({ service: "tasks" })).toBe("tasks");
    expect(serviceOfArgs({ query: "up" })).toBeNull();
    expect(callText({ tool: "logs", service: "tasks", refused: false })).toBe(
      "Lit les journaux de tasks",
    );
    expect(callText({ tool: "pods", service: null, refused: false })).toBe(
      "Liste les pods de l'appli",
    );
    expect(callText({ tool: "weird", service: "x", refused: false })).toBe(
      "Agit sur x",
    );
    expect(callText({ tool: "restart", service: "x", refused: true })).toBe(
      "Action refusée par l'arbitre",
    );
  });
});

describe("callouts", () => {
  const input = {
    slo: hurt,
    lastCall: null,
    lastDiagnosis: null,
    revealed: null,
  };

  it("shows Red's damage and Blue taking it", () => {
    expect(callouts({ ...input, moment: "suffering" })).toEqual({
      red: "Dégâts : réponses en 2,2 s · 10 % d'erreurs",
      blue: "Encaisse : le site ralentit",
    });
  });

  it("keeps the fault secret until the round is over", () => {
    expect(callouts({ ...input, moment: "attack" }).red).toBe(
      "Panne lancée (encore secrète)",
    );
    expect(callouts({ ...input, moment: "blueWins" }).red).toBeNull();
    expect(
      callouts({ ...input, moment: "blueWins", revealed: attack }).red,
    ).toBe("Panne : Latence réseau sur tasks");
  });

  it("grades Blue's diagnosis", () => {
    expect(callouts({ ...input, moment: "counter" }).blue).toBe(
      "Diagnostic juste ✓",
    );
    expect(
      callouts({ ...input, moment: "wrongGuess", lastDiagnosis: "partial" })
        .blue,
    ).toBe("Diagnostic à moitié juste");
  });

  it("has bubbles in the demonstration", () => {
    expect(demoCallouts(2).red).toContain("Dégâts");
    expect(demoCallouts(5).blue).toBe("Appli réparée ✓");
  });
});

describe("defenceAdvice", () => {
  const base: AdviceInput = {
    attack,
    winner: "red",
    diagnoses: [],
    blueActions: 3,
    detected: true,
    effective: true,
    recoveryMs: null,
  };
  const kinds = (input: Partial<AdviceInput>) =>
    defenceAdvice({ ...base, ...input }).reasons.map((reason) => reason.kind);

  it("names a counter per fault kind, once", () => {
    const advice = defenceAdvice({
      ...base,
      attack: {
        ...attack,
        second: { kind: "network_latency", target: "gateway", intensity: null },
      },
    });
    // One per fault kind, then the defence of the game to tick.
    expect(advice.counters).toHaveLength(2);
    expect(advice.counters[0]).toContain("timeouts");
    expect(advice.counters[1]).toBe(
      "Dans le jeu : cocher « Copies de secours » dans « Lancer un match ».",
    );
  });

  it("says when the defences of the match absorbed the attack", () => {
    const on = { spare_copies: true, notify_queue: false, config_guard: false };
    expect(defenceAdvice({ ...base, defences: on }).counters.at(-1)).toBe(
      "Les parades cochées pour ce match ont absorbé cette attaque.",
    );
    expect(defenceAdvice({ ...base, parried: true }).counters.at(-1)).toBe(
      "Les parades cochées pour ce match ont absorbé cette attaque.",
    );
  });

  it("adds nothing when no defence of the game parries the attack", () => {
    const advice = defenceAdvice({
      ...base,
      attack: { ...attack, target: "gateway" },
    });
    expect(advice.counters).toHaveLength(1);
  });

  it("always states the rule of the game first", () => {
    expect(kinds({})[0]).toBe("rule");
  });

  it("tells the mistakes of the AI", () => {
    expect(defenceAdvice({ ...base, blueActions: 0 }).reasons[1]?.text).toBe(
      "Bleu n'a rien tenté pendant la manche.",
    );
    expect(defenceAdvice({ ...base, detected: false }).reasons[1]?.text).toBe(
      "Bleu n'a pas repéré que l'appli souffrait.",
    );
    expect(
      defenceAdvice({ ...base, diagnoses: ["wrong", "wrong"] }).reasons.at(-1)
        ?.text,
    ).toBe("Bleu a nommé une mauvaise panne 2 fois.");
    expect(kinds({ diagnoses: ["partial"] })).toContain("mistake");
  });

  it("praises a win, with how long the app suffered", () => {
    const advice = defenceAdvice({
      ...base,
      winner: "blue",
      diagnoses: ["correct"],
      recoveryMs: 42_300,
    });
    expect(advice.reasons.map((reason) => reason.kind)).toEqual([
      "rule",
      "fine",
    ]);
    expect(advice.reasons[1]?.text).toContain("42 s");
  });

  it("says when the attack did nothing", () => {
    expect(kinds({ effective: false, winner: "blue" })).toEqual([
      "rule",
      "fine",
      "fine",
    ]);
  });
});
