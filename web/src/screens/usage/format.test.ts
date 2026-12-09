import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type { LlmUsage, Tournament } from "../../types/index.ts";
import {
  formatCompact,
  formatDay,
  formatLongDay,
  formatMonth,
  formatPercent,
  formatRoundClock,
  formatTime,
  padNumber,
  tokensOf,
  tournamentName,
  wholePercent,
} from "./format.ts";

const tournament = samples.Tournament[0] as Tournament;

describe("tokensOf", () => {
  it("adds input, output, cache writes and cache reads", () => {
    const usage: LlmUsage = {
      round_id: "round",
      side: "blue",
      model: "claude-opus-5-5",
      input_tokens: 3120,
      output_tokens: 250,
      cache_creation_input_tokens: 10,
      cache_read_input_tokens: 1200,
      duration_ms: 2050,
      cost_micro_usd: 21_850,
    };

    expect(tokensOf(usage)).toBe(4580);
  });
});

describe("formatCompact", () => {
  it("keeps two significant digits from a thousand, as the donut of the mockup", () => {
    expect(formatCompact(0)).toBe("0");
    expect(formatCompact(999)).toBe("999");
    expect(formatCompact(61_400)).toBe("61\u00a0k");
    expect(formatCompact(1_284_000)).toBe("1,3\u00a0M");
    expect(formatCompact(2_600_000)).toBe("2,6\u00a0M");
  });
});

describe("dates and times", () => {
  it("writes the UTC day, month and time of an instant", () => {
    // 23:30 UTC is already the next day in some time zones, never here.
    expect(formatDay("2026-12-07T23:30:00Z")).toBe("7 déc.");
    expect(formatLongDay("2027-01-01T00:00:00Z")).toBe("1 janvier");
    expect(formatMonth("2026-12-01T00:00:00Z")).toBe("décembre");
    expect(formatTime("2026-12-07T15:06:35Z")).toBe("15:06:35 UTC");
  });

  it("writes the round clock in minutes and seconds", () => {
    expect(formatRoundClock(0)).toBe("00:00");
    expect(formatRoundClock(300_000)).toBe("05:00");
    expect(formatRoundClock(600_000)).toBe("10:00");
    expect(formatRoundClock(65_900)).toBe("01:05");
  });

  it("pads round numbers to two digits", () => {
    expect(padNumber(3)).toBe("03");
    expect(padNumber(20)).toBe("20");
  });
});

describe("tournamentName", () => {
  it("is the name of the tournament, or the day it was created", () => {
    const unnamed = (day: string) => `tournoi du ${day}`;

    expect(tournamentName(tournament, unnamed)).toBe(
      tournament.config.name ?? "",
    );
    expect(
      tournamentName(
        { ...tournament, config: { ...tournament.config, name: null } },
        unnamed,
      ),
    ).toBe("tournoi du 7 déc.");
  });
});

describe("percentages", () => {
  it("rounds to whole percents and never reads 0 for a sliver", () => {
    expect(wholePercent(62, 100)).toBe(62);
    expect(wholePercent(0, 100)).toBe(0);
    expect(wholePercent(1, 1000)).toBeNull();
    expect(wholePercent(5, 0)).toBe(0);

    expect(formatPercent(0.618, 1)).toBe("62\u00a0%");
    expect(formatPercent(0.001, 1)).toBe("<1 %");
    expect(formatPercent(0, 1)).toBe("0\u00a0%");
    expect(formatPercent(112, 100)).toBe("112\u00a0%");
  });
});
