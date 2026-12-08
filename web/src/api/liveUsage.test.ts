import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import type { Side, UsageReport, UsageTotals } from "../types/index.ts";
import {
  MAX_REPORT_RECENT_CALLS,
  addCall,
  withLiveUsage,
  type LiveCall,
} from "./liveUsage.ts";

/** A sample, as a response arrives: parsed JSON of the declared type. */
function received<T>(sample: unknown): T {
  return JSON.parse(JSON.stringify(sample)) as T;
}

// The samples: a running tournament of three rounds, the third being played,
// reported up to `seq` 316.
const TOURNAMENT = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
const ROUND_1 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d11";
const ROUND_3 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
// Opened after the report.
const ROUND_4 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d13";
// Of another tournament.
const ELSEWHERE = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d99";

const [roundReport, tournamentReport, monthReport] = samples.UsageReport.map(
  (sample) => received<UsageReport>(sample),
) as [UsageReport, UsageReport, UsageReport];

type CallFields = {
  round?: string;
  side?: Side;
  model?: string;
  input?: number;
  at?: string;
};

/** One model call: `input` + 100 output tokens, 1.5 s, $0.004. */
function call(
  seq: number,
  {
    round = ROUND_3,
    side = "blue",
    model = "claude-opus-5-5",
    input = 1000,
    at = "2026-12-07T15:08:00Z",
  }: CallFields = {},
): LiveCall {
  return {
    seq,
    at,
    usage: {
      round_id: round,
      side,
      model,
      input_tokens: input,
      output_tokens: 100,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: 0,
      duration_ms: 1500,
      cost_micro_usd: 4000,
    },
  };
}

/** `totals` plus `calls` calls made by {@link call} with its defaults. */
function plus(totals: UsageTotals, calls: number): UsageTotals {
  return {
    ...totals,
    calls: totals.calls + calls,
    input_tokens: totals.input_tokens + calls * 1000,
    output_tokens: totals.output_tokens + calls * 100,
    total_tokens: totals.total_tokens + calls * 1100,
    duration_ms: totals.duration_ms + calls * 1500,
    cost_micro_usd: totals.cost_micro_usd + calls * 4000,
  };
}

describe("addCall", () => {
  it("adds every count, and the four token counts to total_tokens", () => {
    const zero: UsageTotals = {
      calls: 0,
      input_tokens: 0,
      output_tokens: 0,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: 0,
      total_tokens: 0,
      duration_ms: 0,
      cost_micro_usd: 0,
    };
    const usage = {
      ...call(1).usage,
      cache_creation_input_tokens: 20,
      cache_read_input_tokens: 300,
    };

    expect(addCall(zero, usage)).toEqual({
      calls: 1,
      input_tokens: 1000,
      output_tokens: 100,
      cache_creation_input_tokens: 20,
      cache_read_input_tokens: 300,
      total_tokens: 1420,
      duration_ms: 1500,
      cost_micro_usd: 4000,
    });
  });
});

describe("withLiveUsage, and last_seq", () => {
  it("returns the report itself when the stream has nothing newer", () => {
    const counted = [call(301), call(316)];

    expect(withLiveUsage(tournamentReport, counted)).toBe(tournamentReport);
    expect(withLiveUsage(tournamentReport, [])).toBe(tournamentReport);
  });

  it("adds only the calls after last_seq", () => {
    const report = withLiveUsage(tournamentReport, [
      call(310),
      call(316),
      call(317),
      call(320),
    ]);

    expect(report.totals.total).toEqual(plus(tournamentReport.totals.total, 2));
    expect(report.last_seq).toBe(320);
  });

  it("counts nothing twice, whatever is applied again", () => {
    const calls = [call(317), call(318, { side: "red" })];
    const once = withLiveUsage(tournamentReport, calls);

    expect(withLiveUsage(tournamentReport, calls)).toEqual(once);
    expect(withLiveUsage(once, calls)).toBe(once);
    expect(withLiveUsage(tournamentReport, [...calls, calls[0]!])).toEqual(
      once,
    );
  });

  it("adds nothing more once a new report counts the calls", () => {
    const next = { ...tournamentReport, last_seq: 318 };

    expect(withLiveUsage(next, [call(317), call(318)])).toBe(next);
  });

  it("counts every call when the stream had no event at the time of the report", () => {
    const report = withLiveUsage(monthReport, [call(1), call(2)]);

    expect(report.last_seq).toBe(2);
    expect(report.totals.total.calls).toBe(2);
  });

  it("leaves the report it was given untouched", () => {
    const before = JSON.stringify(tournamentReport);

    withLiveUsage(tournamentReport, [call(317), call(318, { model: "new" })]);

    expect(JSON.stringify(tournamentReport)).toBe(before);
  });
});

describe("withLiveUsage, sums", () => {
  it("adds a call to its side and to both sides", () => {
    const report = withLiveUsage(tournamentReport, [
      call(317, { side: "red" }),
    ]);

    expect(report.totals).toEqual({
      red: addCall(tournamentReport.totals.red, call(317).usage),
      blue: tournamentReport.totals.blue,
      total: addCall(tournamentReport.totals.total, call(317).usage),
    });
  });

  it("adds a call to its round in the per-round table", () => {
    const report = withLiveUsage(tournamentReport, [
      call(317, { round: ROUND_1 }),
    ]);
    const [first, second, third] = report.rounds;

    expect(first?.usage.total).toEqual(
      plus(tournamentReport.rounds[0]!.usage.total, 1),
    );
    expect(second).toBe(tournamentReport.rounds[1]);
    expect(third).toBe(tournamentReport.rounds[2]);
  });

  it("adds a call to its model, and keeps the largest model first", () => {
    // claude-sonnet-5-5 has 9930 tokens, claude-opus-5-5 46620.
    const report = withLiveUsage(tournamentReport, [
      call(317, { model: "claude-sonnet-5-5", input: 40_000 }),
    ]);

    expect(
      report.by_model.map((entry) => [
        entry.model,
        entry.usage.total.total_tokens,
      ]),
    ).toEqual([
      ["claude-sonnet-5-5", 50_030],
      ["claude-opus-5-5", 46_620],
    ]);
  });

  it("adds a model that had not answered yet, in its place", () => {
    const report = withLiveUsage(tournamentReport, [
      call(317, { model: "claude-haiku-5-5", input: 100 }),
      call(318, { model: "aaa", input: 100 }),
    ]);

    expect(report.by_model.map((entry) => entry.model)).toEqual([
      "claude-opus-5-5",
      "claude-sonnet-5-5",
      "aaa",
      "claude-haiku-5-5",
    ]);
  });

  it("puts the new calls first in the recent calls, newest first, at most 20", () => {
    const calls = Array.from({ length: 25 }, (_, index) => call(317 + index));
    const report = withLiveUsage(tournamentReport, calls);

    expect(report.recent_calls).toHaveLength(MAX_REPORT_RECENT_CALLS);
    expect(report.recent_calls.slice(0, 3).map((entry) => entry.seq)).toEqual([
      341, 340, 339,
    ]);

    const few = withLiveUsage(tournamentReport, [call(318), call(317)]);
    expect(few.recent_calls.map((entry) => entry.seq).slice(0, 4)).toEqual([
      318, 317, 314, 309,
    ]);
  });

  it("leaves what the referee derives as it was", () => {
    const report = withLiveUsage(tournamentReport, [call(317)]);

    expect(report.series).toBe(tournamentReport.series);
    expect(report.budget).toBe(tournamentReport.budget);
    expect(report.blue_efficiency).toBe(tournamentReport.blue_efficiency);
    expect(report.blue_tokens_per_resolved_round).toBe(
      tournamentReport.blue_tokens_per_resolved_round,
    );
    expect(report.round_count).toBe(tournamentReport.round_count);
  });
});

describe("withLiveUsage, scope", () => {
  const { overview } = tournamentReport;

  it("tournament: counts the calls of its rounds, and of the rounds opened since", () => {
    const report = withLiveUsage(
      tournamentReport,
      [call(317, { round: ROUND_4 }), call(318, { round: ELSEWHERE })],
      { [ROUND_4]: TOURNAMENT, [ELSEWHERE]: "another-tournament" },
    );

    expect(report.totals.total).toEqual(plus(tournamentReport.totals.total, 1));
    expect(report.overview.tournament).toEqual(plus(overview.tournament!, 1));
    expect(report.overview.month).toEqual(plus(overview.month, 2));
    // Round 4 is not the latest round of the report, nor in its table.
    expect(report.overview.round).toBe(overview.round);
    expect(report.rounds).toEqual(tournamentReport.rounds);
  });

  it("tournament: does not count a round whose tournament the stream does not know", () => {
    const report = withLiveUsage(tournamentReport, [
      call(317, { round: ROUND_4 }),
    ]);

    expect(report.totals).toBe(tournamentReport.totals);
    expect(report.overview.month).toEqual(plus(overview.month, 1));
  });

  it("round: counts the calls of its round, and the others where they belong", () => {
    const report = withLiveUsage(
      roundReport,
      [call(317), call(318, { round: ROUND_4 })],
      { [ROUND_4]: TOURNAMENT },
    );

    expect(report.totals.total).toEqual(plus(roundReport.totals.total, 1));
    expect(report.overview.round).toEqual(plus(roundReport.overview.round!, 1));
    expect(report.overview.tournament).toEqual(
      plus(roundReport.overview.tournament!, 2),
    );
    expect(report.overview.month).toEqual(plus(roundReport.overview.month, 2));
    expect(report.recent_calls[0]?.seq).toBe(317);
  });

  it("month: counts every call of the month, not those after its end", () => {
    const report = withLiveUsage(monthReport, [
      call(1, { round: ELSEWHERE, side: "red", model: "claude-sonnet-5-5" }),
      call(2),
      call(3, { at: "2027-01-01T00:00:00Z" }),
    ]);

    expect(report.totals.total).toEqual(plus(monthReport.totals.total, 2));
    expect(report.overview.month).toEqual(plus(monthReport.overview.month, 2));
    expect(report.overview.tournament).toBeNull();
    expect(report.overview.round).toBeNull();
    expect(report.recent_calls.map((entry) => entry.seq)).toEqual([2, 1]);
    expect(report.by_model.map((entry) => entry.model)).toEqual([
      "claude-opus-5-5",
      "claude-sonnet-5-5",
    ]);
    expect(report.last_seq).toBe(2);
  });
});
