import { describe, expect, it } from "vitest";
import {
  ROUND_7,
  ROUND_8,
  event,
  finished,
  opened,
  round,
  usage,
} from "../../../live/fixtures.ts";
import type { LiveEvent, UsageTotals } from "../../../live/index.ts";
import { applyEvents, emptyLiveData } from "../../../live/state.ts";
import { initialLiveState, type LiveState } from "../../../live/store.ts";
import type { RoundId } from "../../../types/index.ts";
import {
  SAMPLE_CREDITS,
  createTournamentUsageSelector,
  creditsUsedPercent,
  formatCount,
  formatUsd,
  formatUsdShort,
  tokenSplit,
  totalTokens,
  tournamentUsage,
} from "./usage.ts";

/** The live state after `events`, received in one batch. */
function stateAfter(...events: LiveEvent[]): LiveState {
  return { ...initialLiveState(), ...applyEvents(emptyLiveData(), events) };
}

/** Round `number` of the fixtures' tournament, opened at `seq`. */
function openedRound(seq: number, id: RoundId, number: number): LiveEvent {
  return event(
    seq,
    { type: "round.opened", data: round(id, number) },
    { roundId: id },
  );
}

const TOTALS: UsageTotals = {
  calls: 3,
  inputTokens: 1000,
  outputTokens: 200,
  cacheCreationInputTokens: 30,
  cacheReadInputTokens: 4000,
  durationMs: 9000,
  costMicroUsd: 12_345,
};

describe("totalTokens", () => {
  it("adds input, output, cache writes and cache reads, as the read API's total_tokens", () => {
    expect(totalTokens(TOTALS)).toBe(5230);
  });

  it("is zero for a side the store does not hold", () => {
    expect(totalTokens(null)).toBe(0);
  });
});

describe("tokenSplit", () => {
  it("splits the tokens of the round between the two sides", () => {
    expect(tokenSplit(3380, 6620)).toEqual({
      total: 10_000,
      redPercent: 34,
      bluePercent: 66,
      redWidth: 33.8,
      blueWidth: 66.2,
    });
  });

  it("gives whole percents that add up to 100", () => {
    for (const [red, blue] of [
      [1, 2],
      [1, 1],
      [2, 1],
      [5, 995],
      [12_345, 67_890],
    ]) {
      const split = tokenSplit(red, blue);
      expect((split.redPercent ?? 0) + (split.bluePercent ?? 0)).toBe(100);
      expect(split.redWidth + split.blueWidth).toBeCloseTo(100);
    }
  });

  it("gives all of it to the side that made the only calls", () => {
    expect(tokenSplit(0, 4200)).toMatchObject({
      total: 4200,
      redPercent: 0,
      bluePercent: 100,
      redWidth: 0,
      blueWidth: 100,
    });
    expect(tokenSplit(4200, 0)).toMatchObject({
      redPercent: 100,
      bluePercent: 0,
    });
  });

  it("never reads 0 % for a side that used tokens, nor 100 % for the other", () => {
    expect(tokenSplit(1, 999)).toMatchObject({
      redPercent: 1,
      bluePercent: 99,
    });
    expect(tokenSplit(999, 1)).toMatchObject({
      redPercent: 99,
      bluePercent: 1,
    });
  });

  it("has nothing to split before the first token", () => {
    expect(tokenSplit(0, 0)).toEqual({
      total: 0,
      redPercent: null,
      bluePercent: null,
      redWidth: 0,
      blueWidth: 0,
    });
  });
});

describe("tournamentUsage", () => {
  it("is empty without a round", () => {
    expect(tournamentUsage(initialLiveState())).toEqual({
      rounds: 0,
      complete: false,
      calls: 0,
      tokens: 0,
      costMicroUsd: 0,
    });
  });

  it("is the total of the tournament when every round of it was received", () => {
    const state = stateAfter(
      openedRound(1, "round-1", 1),
      usage(2, "red", "round-1"),
      usage(3, "blue", "round-1"),
      finished(4, "round-1", 1),
      openedRound(5, "round-2", 2),
      usage(6, "blue", "round-2"),
    );

    // Each call of the fixtures: 1,610 tokens and $0.005.
    expect(tournamentUsage(state)).toEqual({
      rounds: 2,
      complete: true,
      calls: 3,
      tokens: 4830,
      costMicroUsd: 15_000,
    });
  });

  it("is partial when the page joined after the first round", () => {
    const state = stateAfter(opened(1), usage(2, "red"), usage(3, "blue"));

    expect(tournamentUsage(state)).toEqual({
      rounds: 1,
      complete: false,
      calls: 2,
      tokens: 3220,
      costMicroUsd: 10_000,
    });
  });

  it("does not count the rounds known only by their end", () => {
    const pastRound = (seq: number, id: RoundId, number: number) =>
      event(
        seq,
        {
          type: "round.finished",
          data: round(id, number, { phase: "finished", winner: "blue" }),
        },
        { roundId: id },
      );
    const state = stateAfter(
      pastRound(1, "round-5", 5),
      pastRound(2, "round-6", 6),
      opened(3),
      usage(4, "blue"),
    );

    expect(tournamentUsage(state)).toMatchObject({
      rounds: 1,
      complete: false,
      calls: 1,
    });
  });

  it("counts a round received whole even when it made no model call", () => {
    const state = stateAfter(
      openedRound(1, "round-1", 1),
      finished(2, "round-1", 1),
      openedRound(3, "round-2", 2),
    );

    expect(tournamentUsage(state)).toMatchObject({
      rounds: 2,
      complete: true,
      calls: 0,
    });
  });

  it("is partial when a hole in the stream hit a round", () => {
    const state = stateAfter(
      openedRound(1, "round-1", 1),
      usage(2, "red", "round-1"),
      // Positions 3 and 4 were lost.
      usage(5, "blue", "round-1"),
    );

    expect(tournamentUsage(state)).toMatchObject({
      rounds: 1,
      complete: false,
      calls: 2,
    });
  });

  it("leaves out the rounds of the previous tournament", () => {
    const other = (seq: number) =>
      event(
        seq,
        {
          type: "round.opened",
          data: { ...round(ROUND_8, 1), tournament_id: "another-tournament" },
        },
        { roundId: ROUND_8 },
      );
    const state = stateAfter(
      opened(1, ROUND_7, 7),
      usage(2, "red", ROUND_7),
      finished(3, ROUND_7, 7),
      other(4),
      usage(5, "blue", ROUND_8),
    );

    expect(tournamentUsage(state)).toEqual({
      rounds: 1,
      complete: true,
      calls: 1,
      tokens: 1610,
      costMicroUsd: 5000,
    });
  });
});

describe("createTournamentUsageSelector", () => {
  it("answers with the same object until the usage changes", () => {
    const select = createTournamentUsageSelector();
    const before = stateAfter(opened(1), usage(2, "red"));
    const first = select(before);

    const text = stateAfter(
      opened(1),
      usage(2, "red"),
      event(3, { type: "agent.text", data: { side: "red", text: "Hm." } }),
    );
    expect(select(text)).toBe(first);

    const more = stateAfter(opened(1), usage(2, "red"), usage(3, "blue"));
    expect(select(more)).not.toBe(first);
    expect(select(more).calls).toBe(2);
  });
});

describe("creditsUsedPercent", () => {
  it("is the share of the monthly allowance used", () => {
    expect(creditsUsedPercent(SAMPLE_CREDITS)).toBe(23.4);
    expect(
      creditsUsedPercent({
        used_micro_usd: 0,
        included_micro_usd: 100_000_000,
      }),
    ).toBe(0);
  });

  it("stops at 100 % when the allowance is exceeded", () => {
    expect(
      creditsUsedPercent({
        used_micro_usd: 130_000_000,
        included_micro_usd: 100_000_000,
      }),
    ).toBe(100);
  });

  it("has no share when the allowance is not known", () => {
    expect(
      creditsUsedPercent({
        used_micro_usd: 5_000_000,
        included_micro_usd: null,
      }),
    ).toBeNull();
    expect(
      creditsUsedPercent({ used_micro_usd: 5_000_000, included_micro_usd: 0 }),
    ).toBeNull();
  });
});

describe("formatting", () => {
  it("writes counts with thousands separators", () => {
    expect(formatCount(0)).toBe("0");
    expect(formatCount(72_240)).toBe("72\u202f240");
  });

  it("writes micro-dollars as dollars and cents", () => {
    expect(formatUsd(0)).toBe("0,00\u00a0$");
    expect(formatUsd(246_960)).toBe("0,25\u00a0$");
    expect(formatUsd(23_400_000)).toBe("23,40\u00a0$");
    expect(formatUsd(1_234_567_890)).toBe("1\u202f234,57\u00a0$");
  });

  it("rounds half a cent up", () => {
    expect(formatUsd(5000)).toBe("0,01\u00a0$");
    expect(formatUsd(15_000)).toBe("0,02\u00a0$");
    expect(formatUsd(1_005_000)).toBe("1,01\u00a0$");
  });

  it("never writes a cost that is not zero as $0.00", () => {
    expect(formatUsd(1)).toBe("<0,01\u00a0$");
    expect(formatUsd(4999)).toBe("<0,01\u00a0$");
  });

  it("drops the cents of a whole amount", () => {
    expect(formatUsdShort(100_000_000)).toBe("100\u00a0$");
    expect(formatUsdShort(100_500_000)).toBe("100,50\u00a0$");
  });
});
