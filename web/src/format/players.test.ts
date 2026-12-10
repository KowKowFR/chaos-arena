import { describe, expect, it } from "vitest";
import type { TournamentConfig } from "../types/index.ts";
import {
  modelInRound,
  modelOf,
  playersInRound,
  swapsInRound,
  slotInRound,
} from "./players.ts";

const SONNET = {
  kind: "ai",
  model: "claude-sonnet-5-5",
  connection: "api_credits",
} as const;
const OPUS = {
  kind: "ai",
  model: "claude-opus-5-5",
  connection: "api_credits",
} as const;

const config = (alternate_roles: boolean): TournamentConfig => ({
  name: null,
  series: null,
  red: SONNET,
  blue: OPUS,
  rounds: 4,
  max_round_duration_ms: 600_000,
  blue_budget: { tool_calls: 30, actions: 4 },
  faults: ["pod_kill"],
  alternate_roles,
  rules: {
    preset: "standard",
    max_faults: 2,
    intensity: "full",
    referee_repairs: true,
    relaxed_pairs: false,
  },
});

describe("players of a round", () => {
  it("swaps the two models in the even rounds of a tournament that alternates roles", () => {
    const swapping = config(true);

    expect(playersInRound(swapping, 1)).toEqual({ red: SONNET, blue: OPUS });
    expect(playersInRound(swapping, 2)).toEqual({ red: OPUS, blue: SONNET });
    expect(swapsInRound(swapping, 3)).toBe(false);
    expect(swapsInRound(swapping, 4)).toBe(true);
    expect(modelInRound(swapping, 2, "red")).toBe("claude-opus-5-5");
    expect(modelInRound(swapping, 2, "blue")).toBe("claude-sonnet-5-5");
  });

  it("keeps the configured players otherwise, baselines included", () => {
    expect(playersInRound(config(false), 2)).toEqual({
      red: SONNET,
      blue: OPUS,
    });
    const baseline: TournamentConfig = {
      ...config(true),
      blue: { kind: "runbook" },
    };
    expect(playersInRound(baseline, 2).red).toEqual(SONNET);
    expect(modelOf({ kind: "runbook" })).toBeNull();
    expect(modelOf({ kind: "random", seed: 7 })).toBeNull();
  });
});

describe("slotInRound", () => {
  it("keeps player A as A when the roles swap", () => {
    expect(slotInRound(config(true), 1, "red")).toBe("A");
    expect(slotInRound(config(true), 2, "red")).toBe("B");
    expect(slotInRound(config(true), 2, "blue")).toBe("A");
    expect(slotInRound(config(false), 2, "red")).toBe("A");
  });
});
