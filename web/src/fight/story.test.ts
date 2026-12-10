import { describe, expect, it } from "vitest";
import { demoBeat } from "./demo.ts";
import { blendBody, bodyOf } from "./moves.ts";
import {
  fightBeat,
  sameBeat,
  SPORTS,
  sportOf,
  suffering,
  type FightInput,
} from "./story.ts";

const calm = {
  gateway_error_rate: 0,
  gateway_latency_p95_ms: 70,
  service_latency_p95_ms: {},
};
const slow = { ...calm, gateway_latency_p95_ms: 400 };

const base: FightInput = {
  round: "r-1",
  phase: "open",
  winner: null,
  attacked: false,
  slo: calm,
  blueSteps: 0,
  lastDiagnosis: null,
};

describe("suffering", () => {
  it("is red above a threshold only", () => {
    expect(suffering(null)).toBe(false);
    expect(suffering(calm)).toBe(false);
    expect(suffering(slow)).toBe(true);
    expect(suffering({ ...calm, gateway_error_rate: 0.05 })).toBe(true);
  });
});

describe("sportOf", () => {
  it("is stable for a round, boxing without one", () => {
    expect(sportOf(null)).toBe("boxing");
    expect(sportOf("abc")).toBe(sportOf("abc"));
  });

  it("is mostly boxing or fencing, sometimes another sport", () => {
    const counts = new Map<string, number>();
    for (let index = 0; index < 2000; index += 1) {
      const sport = sportOf(`round-${index}`);
      counts.set(sport, (counts.get(sport) ?? 0) + 1);
    }
    const main = (counts.get("boxing") ?? 0) + (counts.get("fencing") ?? 0);
    expect(main / 2000).toBeGreaterThan(0.7);
    for (const sport of SPORTS) {
      expect(counts.get(sport) ?? 0).toBeGreaterThan(0);
    }
  });
});

describe("fightBeat", () => {
  const moves = (input: Partial<FightInput>) =>
    fightBeat({ ...base, ...input }).moves;

  it("tells each moment of the round", () => {
    expect(moves({ round: null })).toEqual({ red: "guard", blue: "guard" });
    expect(moves({})).toEqual({ red: "search", blue: "guard" });
    expect(moves({ attacked: true })).toEqual({ red: "attack", blue: "guard" });
    expect(moves({ attacked: true, slo: slow })).toEqual({
      red: "attack",
      blue: "hit",
    });
    expect(moves({ attacked: true, blueSteps: 2 })).toEqual({
      red: "guard",
      blue: "search",
    });
    expect(moves({ attacked: true, lastDiagnosis: "wrong" })).toEqual({
      red: "attack",
      blue: "hit",
    });
    expect(moves({ phase: "recovering", attacked: true })).toEqual({
      red: "hit",
      blue: "counter",
    });
    expect(moves({ phase: "finished", winner: "blue" })).toEqual({
      red: "down",
      blue: "win",
    });
    expect(moves({ phase: "finished", winner: "red" })).toEqual({
      red: "win",
      blue: "down",
    });
  });

  it("says what happened in French, with the sport", () => {
    const beat = fightBeat({ ...base, attacked: true, slo: slow });
    expect(beat.caption).toContain("Rouge touche");
    expect(beat.caption).toContain(
      {
        boxing: "boxe",
        fencing: "escrime",
        mma: "MMA",
        hurdles: "haies",
        golf: "golf",
      }[beat.sport],
    );
  });

  it("compares beats", () => {
    const a = fightBeat(base);
    expect(sameBeat(a, fightBeat(base))).toBe(true);
    expect(sameBeat(a, fightBeat({ ...base, attacked: true }))).toBe(false);
  });
});

describe("demoBeat", () => {
  it("plays a round won by Blue, then one won by Red in another sport", () => {
    expect(demoBeat(5).moves.blue).toBe("win");
    expect(demoBeat(11).moves.red).toBe("win");
    expect(demoBeat(0).sport).not.toBe(demoBeat(6).sport);
  });
});

describe("bodyOf", () => {
  it("moves the fighters in every sport and move", () => {
    for (const sport of SPORTS) {
      for (const move of [
        "idle",
        "guard",
        "search",
        "attack",
        "hit",
        "counter",
        "down",
        "win",
      ] as const) {
        const body = bodyOf(sport, move, 1234, 0, 0.3, true);
        for (const value of Object.values(body).flat()) {
          expect(Number.isFinite(value)).toBe(true);
        }
      }
    }
  });

  it("holds still without motion, a knockdown already on the floor", () => {
    expect(bodyOf("boxing", "guard", 500, 0, 0, false)).toEqual(
      bodyOf("boxing", "guard", 9000, 0, 0, false),
    );
    expect(bodyOf("boxing", "down", 0, 0, 0, false).fall).toBe(1);
  });

  it("blends towards the target", () => {
    const from = bodyOf("boxing", "guard", 0, 0, 0, false);
    const to = bodyOf("boxing", "win", 0, 0, 0, false);
    const half = blendBody(from, to, 120);
    expect(half.shoulder[0]).toBeGreaterThan(from.shoulder[0]);
    expect(half.shoulder[0]).toBeLessThan(to.shoulder[0]);
  });
});
