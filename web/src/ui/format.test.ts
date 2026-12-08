import { describe, expect, it } from "vitest";
import { formatCount, formatUsd, formatUsdShort } from "./format.ts";

describe("formatCount", () => {
  it("groups thousands and drops fractions", () => {
    expect(formatCount(0)).toBe("0");
    expect(formatCount(72_240)).toBe("72,240");
    expect(formatCount(1_284_000)).toBe("1,284,000");
    expect(formatCount(148.5)).toBe("149");
  });
});

describe("formatUsd", () => {
  it("writes millionths of a dollar as dollars and cents", () => {
    expect(formatUsd(0)).toBe("$0.00");
    expect(formatUsd(246_960)).toBe("$0.25");
    expect(formatUsd(23_400_000)).toBe("$23.40");
    expect(formatUsd(1_234_567_890)).toBe("$1,234.57");
  });

  it("rounds half a cent up", () => {
    expect(formatUsd(5000)).toBe("$0.01");
    expect(formatUsd(15_000)).toBe("$0.02");
    expect(formatUsd(1_005_000)).toBe("$1.01");
  });

  it("never writes a cost that is not zero as $0.00", () => {
    expect(formatUsd(1)).toBe("<$0.01");
    expect(formatUsd(4999)).toBe("<$0.01");
  });
});

describe("formatUsdShort", () => {
  it("drops the cents of a round amount only", () => {
    expect(formatUsdShort(100_000_000)).toBe("$100");
    expect(formatUsdShort(100_500_000)).toBe("$100.50");
    expect(formatUsdShort(0)).toBe("$0");
  });
});
