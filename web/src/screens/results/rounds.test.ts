import { describe, expect, it } from "vitest";
import { round } from "./fixtures.ts";
import { roundRows } from "./rounds.ts";

const T = "t";

describe("roundRows", () => {
  it("lists the rounds in the order they were played", () => {
    const rows = roundRows([round(T, 3, "blue"), round(T, 1, "red")]);
    expect(rows.map((row) => row.number)).toEqual([1, 3]);
    expect(rows.map((row) => row.winner)).toEqual(["red", "blue"]);
  });

  it("names the fault, the players and the numbers of each round", () => {
    const summary = {
      ...round(T, 2, "blue"),
      attack: {
        kind: "network_latency" as const,
        target: "tasks" as const,
        intensity: 600,
        justification: "",
        second: {
          kind: "http_error" as const,
          target: "notifier" as const,
          intensity: null,
        },
      },
      detection_ms: 41_000,
      recovery_ms: 95_000,
      useless_actions: 1,
      players: {
        red: { kind: "random" as const, seed: 42 },
        blue: {
          kind: "ai" as const,
          model: "claude-haiku-5-5",
          connection: "api_credits" as const,
        },
      },
    };
    summary.usage = {
      ...summary.usage,
      total: { ...summary.usage.total, cost_micro_usd: 54_000 },
    };

    expect(roundRows([summary])[0]).toMatchObject({
      fault: "Latence réseau · tasks + Réponses en erreur · notifier",
      red: "aléatoire",
      blue: "claude-haiku-5-5",
      running: false,
      detectionMs: 41_000,
      recoveryMs: 95_000,
      attempts: 0,
      uselessActions: 1,
      costMicroUsd: 54_000,
    });
  });

  it("shows a dash for a round without attack or recorded players", () => {
    const [row] = roundRows([round(T, 1, "playing")]);
    expect(row).toMatchObject({
      fault: "–",
      red: null,
      blue: null,
      running: true,
    });
  });
});
