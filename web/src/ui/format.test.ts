import { describe, expect, it } from "vitest";
import { formatCount, formatUsd, formatUsdShort } from "./format.ts";

// fr-FR: a narrow no-break space groups thousands, a no-break space comes
// before the dollar sign, and the decimal separator is a comma.
const THIN = " ";
const NBSP = " ";

describe("formatCount", () => {
  it("groups thousands and drops fractions", () => {
    expect(formatCount(0)).toBe("0");
    expect(formatCount(72_240)).toBe(`72${THIN}240`);
    expect(formatCount(1_284_000)).toBe(`1${THIN}284${THIN}000`);
    expect(formatCount(148.5)).toBe("149");
  });
});

describe("formatUsd", () => {
  it("writes millionths of a dollar as dollars and cents, in US dollars", () => {
    expect(formatUsd(0)).toBe(`0,00${NBSP}$`);
    expect(formatUsd(246_960)).toBe(`0,25${NBSP}$`);
    expect(formatUsd(23_400_000)).toBe(`23,40${NBSP}$`);
    expect(formatUsd(1_234_567_890)).toBe(`1${THIN}234,57${NBSP}$`);
  });

  it("rounds half a cent up", () => {
    expect(formatUsd(5000)).toBe(`0,01${NBSP}$`);
    expect(formatUsd(15_000)).toBe(`0,02${NBSP}$`);
    expect(formatUsd(1_005_000)).toBe(`1,01${NBSP}$`);
  });

  it("never writes a cost that is not zero as 0,00 $", () => {
    expect(formatUsd(1)).toBe(`<0,01${NBSP}$`);
    expect(formatUsd(4999)).toBe(`<0,01${NBSP}$`);
  });
});

describe("formatUsdShort", () => {
  it("drops the cents of a round amount only", () => {
    expect(formatUsdShort(100_000_000)).toBe(`100${NBSP}$`);
    expect(formatUsdShort(100_500_000)).toBe(`100,50${NBSP}$`);
    expect(formatUsdShort(0)).toBe(`0${NBSP}$`);
  });
});
