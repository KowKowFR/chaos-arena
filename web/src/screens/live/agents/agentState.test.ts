import { describe, expect, it } from "vitest";
import {
  agentState,
  type AgentStateInput,
  type AgentStateKind,
  type AgentTone,
} from "./agentState.ts";

/** A round being played, connected, nothing received from either side. */
const PLAYING: Omit<AgentStateInput, "side"> = {
  connection: "open",
  hasRound: true,
  phase: "open",
  winner: null,
  attacked: false,
  writing: false,
  started: false,
  allowedCalls: 0,
  repairStarted: false,
};

const red = (input: Partial<AgentStateInput> = {}) =>
  agentState({ ...PLAYING, side: "red", ...input });
const blue = (input: Partial<AgentStateInput> = {}) =>
  agentState({ ...PLAYING, side: "blue", ...input });

describe("agentState, both sides", () => {
  it.each<[string, Partial<AgentStateInput>, AgentStateKind]>([
    ["the first connection", { connection: "connecting" }, "connecting"],
    ["a closed stream", { connection: "closed" }, "connecting"],
    ["a lost connection", { connection: "reconnecting" }, "disconnected"],
    [
      "a lost connection, whatever the round",
      { connection: "reconnecting", phase: "finished", winner: "red" },
      "disconnected",
    ],
    ["no round", { hasRound: false, phase: null }, "no_round"],
    [
      "a phase not received, while the side writes",
      { phase: null, writing: true },
      "thinking",
    ],
    ["a phase not received, in silence", { phase: null }, "waiting"],
    [
      "a round over without a winner",
      { phase: "finished", winner: null },
      "no_winner",
    ],
  ])("%s", (_name, input, kind) => {
    expect(red(input).kind).toBe(kind);
    expect(blue(input).kind).toBe(kind);
  });

  it("says who won a finished round, a timeout included", () => {
    // A timeout during Blue's investigation: Red wins.
    const timeout: Partial<AgentStateInput> = {
      phase: "finished",
      winner: "red",
      attacked: true,
      started: true,
      allowedCalls: 4,
    };

    expect(red(timeout)).toMatchObject({ kind: "won", tone: "success" });
    expect(blue(timeout)).toMatchObject({ kind: "lost", tone: "muted" });
    expect(blue({ phase: "finished", winner: "blue" }).kind).toBe("won");
  });
});

describe("agentState, Red", () => {
  it.each<[string, Partial<AgentStateInput>, AgentStateKind, AgentTone]>([
    ["calm, writing", { writing: true }, "thinking", "side"],
    ["calm, silent", {}, "waiting_turn", "muted"],
    ["its turn, silent", { phase: "attack" }, "thinking", "side"],
    [
      "its turn, attack applied",
      { phase: "attack", attacked: true },
      "watching_impact",
      "muted",
    ],
    [
      "the fault active",
      { phase: "in_progress", attacked: true, writing: true },
      "watching_impact",
      "muted",
    ],
    [
      "the fault active, the attack event lost",
      { phase: "in_progress" },
      "watching_impact",
      "muted",
    ],
    [
      "Blue found it",
      { phase: "recovering", attacked: true },
      "waiting_result",
      "muted",
    ],
  ])("%s", (_name, input, kind, tone) => {
    expect(red(input)).toMatchObject({ kind, tone });
  });
});

describe("agentState, Blue", () => {
  it.each<[string, Partial<AgentStateInput>, AgentStateKind, AgentTone]>([
    ["calm, nothing received", {}, "not_started", "muted"],
    [
      "the fault active, nothing received",
      { phase: "in_progress", attacked: true },
      "not_started",
      "muted",
    ],
    ["calm, started", { started: true }, "watching", "side"],
    [
      "Red's turn, started",
      { phase: "attack", started: true, allowedCalls: 1 },
      "watching",
      "side",
    ],
    [
      "the fault active, no search yet",
      { phase: "in_progress", started: true, writing: true },
      "watching",
      "side",
    ],
    [
      "the fault active, searching",
      { phase: "in_progress", started: true, allowedCalls: 3 },
      "investigating",
      "side",
    ],
    [
      "after its first action or diagnosis",
      {
        phase: "in_progress",
        started: true,
        allowedCalls: 5,
        repairStarted: true,
      },
      "repairing",
      "side",
    ],
    [
      "the SLOs recovering",
      { phase: "recovering", started: true, repairStarted: true },
      "waiting_green",
      "success",
    ],
  ])("%s", (_name, input, kind, tone) => {
    expect(blue(input)).toMatchObject({ kind, tone });
  });

  it("counts the searches the referee allowed", () => {
    const state = blue({
      phase: "in_progress",
      started: true,
      allowedCalls: 3,
    });

    expect(state.searches).toBe(3);
  });
});

describe("agentState, the live dot", () => {
  it("pulses while the side writes and is at work", () => {
    expect(red({ writing: true }).live).toBe(true);
    expect(blue({ started: true, writing: true }).live).toBe(true);
    expect(red({ phase: "in_progress", writing: true }).live).toBe(true);
    expect(red().live).toBe(false);
  });

  it("stays still when the side is not at work, even if text arrives", () => {
    for (const input of [
      { connection: "reconnecting" as const },
      { connection: "connecting" as const },
      { hasRound: false, phase: null },
      { phase: "finished" as const, winner: "red" as const },
    ]) {
      expect(red({ ...input, writing: true }).live).toBe(false);
    }
  });
});
