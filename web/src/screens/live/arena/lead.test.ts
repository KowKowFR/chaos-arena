import { describe, expect, it } from "vitest";
import {
  LEAD_EASING_MS,
  LEAD_FLOOR,
  LEAD_GAIN,
  leaderOf,
  leadMix,
  scoreLead,
  settle,
} from "./lead.ts";

describe("scoreLead", () => {
  it("is 0 without a score and when level", () => {
    expect(scoreLead(null)).toBe(0);
    expect(scoreLead({ red: 0, blue: 0 })).toBe(0);
    expect(scoreLead({ red: 412, blue: 412 })).toBe(0);
  });

  it("is the gap as a share of the points, negative when Red leads", () => {
    expect(scoreLead({ red: 412, blue: 538 })).toBeCloseTo(126 / 950);
    expect(scoreLead({ red: 538, blue: 412 })).toBeCloseTo(-126 / 950);
    expect(scoreLead({ red: 0, blue: 1000 })).toBe(1);
    expect(scoreLead({ red: 1000, blue: 0 })).toBe(-1);
  });

  it("measures the first points against the floor, not the total", () => {
    // 20 points to none is not a rout.
    expect(scoreLead({ red: 0, blue: 20 })).toBeCloseTo(20 / LEAD_FLOOR);
    expect(scoreLead({ red: 10, blue: 90 })).toBeCloseTo(80 / LEAD_FLOOR);
    // Past the floor, the total counts.
    expect(scoreLead({ red: 100, blue: 300 })).toBeCloseTo(200 / 400);
  });

  it("stays within [-1, 1] with negative scores (penalties)", () => {
    for (const score of [
      { red: 135, blue: -10 },
      { red: -500, blue: 400 },
      { red: -10, blue: -900 },
    ]) {
      const lead = scoreLead(score);
      expect(lead).toBeGreaterThanOrEqual(-1);
      expect(lead).toBeLessThanOrEqual(1);
      expect(Math.sign(lead)).toBe(Math.sign(score.blue - score.red));
    }
  });
});

describe("leadMix", () => {
  it("is neutral at 0 and keeps the sign of the lead", () => {
    expect(leadMix(0)).toBe(0);
    expect(leadMix(0.2)).toBeGreaterThan(0);
    expect(leadMix(-0.2)).toBeLessThan(0);
    expect(leadMix(-0.2)).toBe(-leadMix(0.2));
  });

  it("grows with the lead, faster at first (ease-out)", () => {
    const steps = [0, 0.05, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
    const mixes = steps.map(leadMix);
    for (let index = 1; index < mixes.length; index += 1) {
      expect(mixes[index]).toBeGreaterThan(mixes[index - 1]);
    }
    // The first tenth of a lead moves the color more than the next one.
    expect(leadMix(0.1) - leadMix(0)).toBeGreaterThan(
      leadMix(0.2) - leadMix(0.1),
    );
  });

  it("lights the rack half way for 538 to 412 and fully from two thirds", () => {
    expect(leadMix(scoreLead({ red: 412, blue: 538 }))).toBeCloseTo(0.486, 2);
    expect(leadMix(scoreLead({ red: 300, blue: 700 }))).toBeCloseTo(0.936, 2);
    expect(leadMix(1 / LEAD_GAIN)).toBe(1);
    expect(leadMix(1)).toBe(1);
    expect(leadMix(-1)).toBe(-1);
  });
});

describe("leaderOf", () => {
  it("names the side ahead, nobody when level or without a score", () => {
    expect(leaderOf({ red: 412, blue: 538 })).toBe("blue");
    expect(leaderOf({ red: 135, blue: -10 })).toBe("red");
    expect(leaderOf({ red: 7, blue: 7 })).toBeNull();
    expect(leaderOf(null)).toBeNull();
  });
});

describe("settle", () => {
  it("covers about 63 % of the way in one time constant", () => {
    expect(settle(0, 1, LEAD_EASING_MS)).toBeCloseTo(1 - Math.exp(-1));
    expect(settle(1, -1, LEAD_EASING_MS)).toBeCloseTo(-1 + 2 * Math.exp(-1));
  });

  it("does not move without time, and lands on the target in the end", () => {
    expect(settle(0.2, 0.8, 0)).toBe(0.2);
    expect(settle(0.2, 0.8, Infinity)).toBe(0.8);
    expect(settle(0.2, 0.8, 50 * LEAD_EASING_MS)).toBe(0.8);
  });

  it("snaps onto the target once close enough, so an animation can end", () => {
    expect(settle(0.8005, 0.8, 1)).toBe(0.8);
  });

  it("jumps without a time constant", () => {
    expect(settle(0.2, 0.8, 16, 0)).toBe(0.8);
  });
});
