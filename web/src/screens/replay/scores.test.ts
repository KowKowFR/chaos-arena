import { describe, expect, it } from "vitest";
import { LOST, RUNNING, callStep } from "./fixtures.ts";
import { barWidth, formatPoints, percent, scoreScale } from "./scores.ts";

describe("scoreScale", () => {
  it("is the highest score either side reached in the round", () => {
    expect(scoreScale(LOST.steps)).toBe(135);
    expect(scoreScale(RUNNING.steps)).toBe(15);
  });

  it("is 0 without a positive score", () => {
    expect(scoreScale([])).toBe(0);
    expect(
      scoreScale([{ ...callStep(10, "pods"), score: { red: -5, blue: -10 } }]),
    ).toBe(0);
  });
});

describe("percent", () => {
  it("prints a share as a CSS percentage, to a tenth", () => {
    expect(percent(1)).toBe("100%");
    expect(percent(1 / 6)).toBe("16.7%");
    expect(percent(0.5)).toBe("50%");
    expect(percent(0)).toBe("0%");
  });

  it("stays within the track", () => {
    expect(percent(1.5)).toBe("100%");
    expect(percent(-0.2)).toBe("0%");
    expect(percent(Number.NaN)).toBe("0%");
  });
});

describe("barWidth", () => {
  it("fills the bar in proportion to the scale", () => {
    expect(barWidth(135, 135)).toBe("100%");
    expect(barWidth(40, 135)).toBe("29.6%");
    expect(barWidth(10, 135)).toBe("7.4%");
  });

  it("leaves the bar empty for no points, penalties or no scale", () => {
    expect(barWidth(0, 135)).toBe("0%");
    expect(barWidth(-10, 135)).toBe("0%");
    expect(barWidth(10, 0)).toBe("0%");
    expect(barWidth(Number.NaN, 135)).toBe("0%");
  });

  it("never overflows the track", () => {
    expect(barWidth(200, 135)).toBe("100%");
  });
});

describe("formatPoints", () => {
  it("prints points with a sign and thousands separators", () => {
    expect(formatPoints(135)).toBe("135");
    expect(formatPoints(1250)).toBe("1\u202f250");
    expect(formatPoints(-10)).toBe("-10");
  });
});
