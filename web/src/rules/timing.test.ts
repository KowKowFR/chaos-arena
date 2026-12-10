import { describe, expect, it } from "vitest";
import { spokenDuration, timingOfPhases, timingText } from "./timing.ts";

describe("round timing", () => {
  it("says durations as people do", () => {
    expect(spokenDuration(48_000)).toBe("48 s");
    expect(spokenDuration(64_000)).toBe("1 min 04");
    expect(spokenDuration(600_000)).toBe("10 min");
  });

  it("tells Red's time, Blue's time, the limit and who made it", () => {
    expect(
      timingText({
        attackMs: 64_000,
        defenceMs: 300_000,
        limitMs: 600_000,
        winner: "red",
      }),
    ).toBe(
      "Rouge a attaqué en 1 min 04 · Bleu a eu 5 min · limite de la manche : 10 min · Bleu n'a pas réparé à temps",
    );
    expect(
      timingText({
        attackMs: 30_000,
        defenceMs: null,
        limitMs: null,
        winner: null,
      }),
    ).toBe("Rouge a attaqué en 30 s · manche en cours");
    expect(
      timingText({
        attackMs: null,
        defenceMs: null,
        limitMs: 600_000,
        winner: null,
      }),
    ).toBe("");
  });

  it("reads the times from the phase changes of a live round", () => {
    expect(
      timingOfPhases("2026-12-10T10:00:00Z", [
        { phase: "attack", at: "2026-12-10T10:00:05Z" },
        { phase: "in_progress", at: "2026-12-10T10:00:40Z" },
        { phase: "finished", at: "2026-12-10T10:02:10Z" },
      ]),
    ).toEqual({ attackMs: 40_000, defenceMs: 90_000 });
    expect(timingOfPhases(null, [])).toEqual({
      attackMs: null,
      defenceMs: null,
    });
  });
});
