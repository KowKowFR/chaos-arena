import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import type {
  RoundLog,
  TournamentResults,
  UsageReport,
} from "../types/index.ts";
import { ApiError, type ApiErrorKind } from "./error.ts";
import {
  MAX_RETRIES_SERVER,
  MAX_RETRIES_UNREACHABLE,
  hasRunningMatchup,
  isRoundInPlay,
  isUsageMoving,
  retryDelayMs,
  shouldRetryRead,
} from "./policy.ts";

/** A sample, as a response arrives: parsed JSON of the declared type. */
function received<T>(sample: unknown): T {
  return JSON.parse(JSON.stringify(sample)) as T;
}

function error(kind: ApiErrorKind): ApiError {
  return new ApiError({ kind, method: "GET", path: "/api/models" });
}

/** How many times a read that keeps failing with `kind` is retried. */
function retriesOf(kind: ApiErrorKind): number {
  let failures = 0;
  while (shouldRetryRead(failures, error(kind))) {
    failures += 1;
  }
  return failures;
}

describe("the retry policy of reads", () => {
  it.each<[ApiErrorKind, number]>([
    ["unreachable", MAX_RETRIES_UNREACHABLE],
    ["timeout", MAX_RETRIES_UNREACHABLE],
    ["server", MAX_RETRIES_SERVER],
    ["not_found", 0],
    ["rejected", 0],
    ["invalid_response", 0],
    ["aborted", 0],
  ])("retries %s %i times", (kind, retries) => {
    expect(retriesOf(kind)).toBe(retries);
  });

  it("retries an unreachable referee twice and the referee's own failure once", () => {
    expect([MAX_RETRIES_UNREACHABLE, MAX_RETRIES_SERVER]).toEqual([2, 1]);
  });

  it("waits 1 s, then 2 s, then at most 4 s", () => {
    expect([0, 1, 2, 3, 10].map(retryDelayMs)).toEqual([
      1_000, 2_000, 4_000, 4_000, 4_000,
    ]);
  });
});

describe("what tells settled data from moving data", () => {
  const results = received<TournamentResults>(samples.TournamentResults[0]);
  const [finishedLog, playedLog] = samples.RoundLog.map((sample) =>
    received<RoundLog>(sample),
  );
  const [roundReport, , emptyReport] = samples.UsageReport.map((sample) =>
    received<UsageReport>(sample),
  );

  it("results move while one matchup of the series is running", () => {
    expect(hasRunningMatchup(results)).toBe(true);

    const over: TournamentResults = {
      ...results,
      matchups: results.matchups.map((matchup) => ({
        ...matchup,
        tournament: { ...matchup.tournament, status: "finished" },
      })),
    };
    expect(hasRunningMatchup(over)).toBe(false);
    expect(hasRunningMatchup(undefined)).toBe(false);
  });

  it("a round log moves until the round is finished", () => {
    expect(isRoundInPlay(playedLog)).toBe(true);
    expect(isRoundInPlay(finishedLog)).toBe(false);
    expect(isRoundInPlay(undefined)).toBe(false);
  });

  it("a usage report moves while its tournament is running", () => {
    expect(isUsageMoving(roundReport)).toBe(true);
    expect(isUsageMoving(emptyReport)).toBe(false);
    expect(isUsageMoving(undefined)).toBe(false);
  });

  it("reads what is inside defensively, as only the top level is checked", () => {
    const broken = { tournament_id: "x", matchups: [null, {}] };

    expect(hasRunningMatchup(broken as unknown as TournamentResults)).toBe(
      false,
    );
    expect(isRoundInPlay({ summary: {} } as unknown as RoundLog)).toBe(false);
  });
});
