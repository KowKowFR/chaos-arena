import { describe, expect, it } from "vitest";
import {
  formatCredits,
  formatRoundDuration,
  formatTournamentDuration,
} from "./format.ts";

describe("formatRoundDuration", () => {
  it("gives whole minutes in minutes", () => {
    expect(formatRoundDuration(600_000)).toBe("10 min");
    expect(formatRoundDuration(60_000)).toBe("1 min");
    expect(formatRoundDuration(7_200_000)).toBe("120 min");
  });

  it("gives any other duration in seconds", () => {
    expect(formatRoundDuration(90_000)).toBe("90 s");
    expect(formatRoundDuration(1_500)).toBe("1,5 s");
  });
});

describe("formatTournamentDuration", () => {
  it("gives hours with one decimal at most, as the mockup", () => {
    // 20, 10 and 5 rounds of 18 minutes.
    expect(formatTournamentDuration(21_600_000)).toBe("6 h");
    expect(formatTournamentDuration(10_800_000)).toBe("3 h");
    expect(formatTournamentDuration(5_400_000)).toBe("1,5 h");
    expect(formatTournamentDuration(3_600_000)).toBe("1 h");
    expect(formatTournamentDuration(4_000_000)).toBe("1,1 h");
  });

  it("gives whole minutes under an hour", () => {
    expect(formatTournamentDuration(2_700_000)).toBe("45 min");
    expect(formatTournamentDuration(90_000)).toBe("2 min");
    expect(formatTournamentDuration(0)).toBe("0 min");
  });

  it("goes to hours as soon as the minutes round to sixty", () => {
    expect(formatTournamentDuration(3_570_000)).toBe("1 h");
    expect(formatTournamentDuration(3_500_000)).toBe("58 min");
  });
});

describe("formatCredits", () => {
  it("gives dollars and cents", () => {
    expect(formatCredits(10_200_000)).toBe("10,20\u00a0$");
    expect(formatCredits(700_000)).toBe("0,70\u00a0$");
    expect(formatCredits(150_000)).toBe("0,15\u00a0$");
    expect(formatCredits(1_234_567_890)).toBe("1\u202f234,57\u00a0$");
  });

  it("rounds half a cent up", () => {
    expect(formatCredits(5_000)).toBe("0,01\u00a0$");
    expect(formatCredits(15_000)).toBe("0,02\u00a0$");
  });

  it("never reads $0.00 for an amount that is not zero", () => {
    expect(formatCredits(4_999)).toBe("<0,01\u00a0$");
    expect(formatCredits(1)).toBe("<0,01\u00a0$");
    expect(formatCredits(0)).toBe("0,00\u00a0$");
  });
});
