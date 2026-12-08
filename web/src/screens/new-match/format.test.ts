import { describe, expect, it } from "vitest";
import { formatRoundDuration } from "./format.ts";

describe("formatRoundDuration", () => {
  it("gives whole minutes in minutes", () => {
    expect(formatRoundDuration(600_000)).toBe("10 min");
    expect(formatRoundDuration(60_000)).toBe("1 min");
    expect(formatRoundDuration(7_200_000)).toBe("120 min");
  });

  it("gives any other duration in seconds", () => {
    expect(formatRoundDuration(90_000)).toBe("90 s");
    expect(formatRoundDuration(1_500)).toBe("1.5 s");
  });
});
