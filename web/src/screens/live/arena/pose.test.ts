import { describe, expect, it } from "vitest";
import { heroPose, type PoseInput } from "./pose.ts";

/** A side in a round being played, connected, quiet. */
function input(overrides: Partial<PoseInput> = {}): PoseInput {
  return {
    side: "blue",
    live: true,
    hasRound: true,
    phase: "open",
    winner: null,
    attacked: false,
    active: false,
    started: false,
    ...overrides,
  };
}

describe("heroPose, for both sides", () => {
  it.each(["red", "blue"] as const)(
    "rests while the stream is not current or there is no round (%s)",
    (side) => {
      const busy = {
        side,
        active: true,
        started: true,
        phase: "attack" as const,
      };
      expect(heroPose(input({ ...busy, live: false }))).toBe("idle");
      expect(heroPose(input({ ...busy, hasRound: false }))).toBe("idle");
    },
  );

  it.each(["red", "blue"] as const)(
    "cheers a won round, slumps over a lost one (%s)",
    (side) => {
      const other = side === "red" ? "blue" : "red";
      const over = { side, phase: "finished" as const, active: true };
      expect(heroPose(input({ ...over, winner: side }))).toBe("cheer");
      expect(heroPose(input({ ...over, winner: other }))).toBe("slump");
      expect(heroPose(input({ ...over, winner: null }))).toBe("idle");
    },
  );

  it.each(["red", "blue"] as const)(
    "types while something of the side just arrived (%s)",
    (side) => {
      for (const phase of [
        null,
        "open",
        "attack",
        "in_progress",
        "recovering",
      ] as const) {
        expect(heroPose(input({ side, phase, active: true }))).toBe("typing");
      }
    },
  );
});

describe("heroPose, Red", () => {
  it("types through its turn, until the attack is applied", () => {
    expect(heroPose(input({ side: "red", phase: "attack" }))).toBe("typing");
    expect(
      heroPose(input({ side: "red", phase: "attack", attacked: true })),
    ).toBe("idle");
  });

  it("rests in the calm, while Blue works and while the SLOs recover", () => {
    for (const phase of ["open", "in_progress", "recovering", null] as const) {
      expect(
        heroPose(input({ side: "red", phase, started: true, attacked: true })),
      ).toBe("idle");
    }
  });
});

describe("heroPose, Blue", () => {
  it("types through its investigation once it has started", () => {
    expect(
      heroPose(input({ phase: "in_progress", started: true, attacked: true })),
    ).toBe("typing");
  });

  it("rests before it has started, in the calm and while the SLOs recover", () => {
    expect(heroPose(input({ phase: "in_progress", started: false }))).toBe(
      "idle",
    );
    expect(heroPose(input({ phase: "open", started: true }))).toBe("idle");
    expect(heroPose(input({ phase: "attack", started: true }))).toBe("idle");
    expect(heroPose(input({ phase: "recovering", started: true }))).toBe(
      "idle",
    );
  });
});
