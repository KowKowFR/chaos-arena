import { describe, expect, it } from "vitest";
import {
  formatClock,
  formatCount,
  formatDuration,
  formatPercent,
} from "./format.ts";

describe("formatCount", () => {
  it("groups the thousands", () => {
    expect(formatCount(3420)).toBe("3\u202f420");
    expect(formatCount(7)).toBe("7");
  });

  it("keeps the sign of a penalty, and never writes -0", () => {
    expect(formatCount(-15)).toBe("-15");
    expect(formatCount(-0)).toBe("0");
  });
});

describe("formatPercent", () => {
  it("writes a whole percent", () => {
    expect(formatPercent(82)).toBe("82\u00a0%");
    expect(formatPercent(0)).toBe("0\u00a0%");
  });
});

describe("formatDuration", () => {
  it("writes whole seconds under a minute", () => {
    expect(formatDuration(41_000)).toBe("41 s");
    expect(formatDuration(27_500)).toBe("28 s");
    expect(formatDuration(0)).toBe("0 s");
  });

  it("writes minutes and seconds from a minute", () => {
    expect(formatDuration(168_000)).toBe("2 min 48 s");
    expect(formatDuration(59_600)).toBe("1 min 00 s");
    expect(formatDuration(600_000)).toBe("10 min 00 s");
  });
});

describe("formatClock", () => {
  it("writes minutes and two-digit seconds", () => {
    expect(formatClock(48_000)).toBe("0:48");
    expect(formatClock(220_000)).toBe("3:40");
    expect(formatClock(600_000)).toBe("10:00");
  });
});
