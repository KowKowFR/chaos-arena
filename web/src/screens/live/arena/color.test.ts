import { describe, expect, it } from "vitest";
import {
  mixOklab,
  parseHex,
  rackLight,
  scale,
  toHex,
  type Rgb,
} from "./color.ts";

/** Relative luminance (WCAG), to compare how light two colors are. */
function luminance({ r, g, b }: Rgb): number {
  const linear = (c: number) =>
    c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

const WHITE: Rgb = { r: 1, g: 1, b: 1 };
const RED = parseHex("#BA162A") as Rgb;
const BLUE = parseHex("#3456CF") as Rgb;
const NEUTRAL = parseHex("#F7F7F8") as Rgb;

describe("parseHex", () => {
  it("reads the forms the tokens are written in", () => {
    expect(parseHex("#FFFFFF")).toEqual(WHITE);
    expect(parseHex("#fff")).toEqual(WHITE);
    expect(toHex(parseHex("#BA162A") as Rgb)).toBe("#ba162a");
    // A tint token: the alpha pair is ignored.
    expect(toHex(parseHex("#BA162A14") as Rgb)).toBe("#ba162a");
    expect(parseHex("  #3456CF ")).toEqual(BLUE);
  });

  it("answers null for anything else", () => {
    for (const text of [
      "",
      "red",
      "#12",
      "#GGGGGG",
      "rgb(1, 2, 3)",
      "3456CF",
    ]) {
      expect(parseHex(text)).toBeNull();
    }
  });
});

describe("toHex", () => {
  it("rounds each channel and keeps it within range", () => {
    expect(toHex({ r: 0, g: 0.5, b: 1 })).toBe("#0080ff");
    expect(toHex({ r: -0.2, g: 1.4, b: 0.999 })).toBe("#00ffff");
  });
});

describe("mixOklab", () => {
  it("gives each end at 0 and 1, and clamps the amount", () => {
    expect(mixOklab(RED, BLUE, 0)).toEqual(RED);
    expect(mixOklab(RED, BLUE, 1)).toEqual(BLUE);
    expect(mixOklab(RED, BLUE, -3)).toEqual(RED);
    expect(mixOklab(RED, BLUE, 7)).toEqual(BLUE);
  });

  it("goes from neutral to the side color with an even lightness", () => {
    const steps = [0, 0.25, 0.5, 0.75, 1].map((amount) =>
      luminance(mixOklab(NEUTRAL, BLUE, amount)),
    );
    for (let index = 1; index < steps.length; index += 1) {
      expect(steps[index]).toBeLessThan(steps[index - 1]);
    }
    // Not darker in the middle than at the end, as an sRGB blend of red and
    // blue would be.
    expect(luminance(mixOklab(RED, BLUE, 0.5))).toBeGreaterThan(
      Math.min(luminance(RED), luminance(BLUE)) * 0.9,
    );
  });

  it("returns channels within [0, 1]", () => {
    const mixed = mixOklab({ r: 1, g: 0, b: 0 }, { r: 0, g: 1, b: 1 }, 0.37);
    for (const channel of [mixed.r, mixed.g, mixed.b]) {
      expect(channel).toBeGreaterThanOrEqual(0);
      expect(channel).toBeLessThanOrEqual(1);
    }
  });
});

describe("scale", () => {
  it("dims or brightens a color, within range", () => {
    expect(scale({ r: 0.5, g: 0.2, b: 1 }, 0.5)).toEqual({
      r: 0.25,
      g: 0.1,
      b: 0.5,
    });
    expect(scale({ r: 0.8, g: 0.2, b: 1 }, 2)).toEqual({ r: 1, g: 0.4, b: 1 });
  });
});

describe("rackLight", () => {
  const colors = { neutral: NEUTRAL, red: RED, blue: BLUE };

  it("is neutral when level and the side's color at full lead", () => {
    expect(rackLight(0, colors)).toEqual(NEUTRAL);
    expect(rackLight(-1, colors)).toEqual(RED);
    expect(rackLight(1, colors)).toEqual(BLUE);
  });

  it("leans towards the leader as the mix grows", () => {
    const blueish = rackLight(0.5, colors);
    expect(blueish.b).toBeGreaterThan(blueish.r);
    const reddish = rackLight(-0.5, colors);
    expect(reddish.r).toBeGreaterThan(reddish.b);
    expect(rackLight(0.5, colors)).toEqual(mixOklab(NEUTRAL, BLUE, 0.5));
    expect(rackLight(-0.25, colors)).toEqual(mixOklab(NEUTRAL, RED, 0.25));
  });
});
