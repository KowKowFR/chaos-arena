import { describe, expect, expectTypeOf, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import type { UsagePeriod, UsageQuery } from "../types/index.ts";
import {
  API_BASE,
  PERIOD_PARAM,
  ROUND_ID_PARAM,
  TOURNAMENT_ID_PARAM,
  apiPaths,
  toUsageQuery,
  usageSearch,
  type UsageScope,
} from "./paths.ts";

// The ids of `common::testing`: the Rust tests of `read_api::paths` pin the
// same paths with them (crates/common/src/read_api/paths.rs).
const TOURNAMENT = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
const ROUND = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

describe("apiPaths, against common::read_api::paths", () => {
  it("puts the fixed paths under the base", () => {
    expect(API_BASE).toBe("/api");
    expect(apiPaths.models).toBe("/api/models");
    expect(apiPaths.tournaments).toBe("/api/tournaments");
  });

  it("puts the id in the path of a resource", () => {
    expect(apiPaths.results(TOURNAMENT)).toBe(
      "/api/tournaments/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00/results",
    );
    expect(apiPaths.log(ROUND)).toBe(
      "/api/rounds/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01/log",
    );
    expect(apiPaths.stop(TOURNAMENT)).toBe(
      "/api/tournaments/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00/stop",
    );
  });

  it("keeps an id taken from a URL inside its path segment", () => {
    expect(apiPaths.results("a/b?c")).toBe(
      "/api/tournaments/a%2Fb%3Fc/results",
    );
    expect(apiPaths.log("../models")).toBe("/api/rounds/..%2Fmodels/log");
    expect(apiPaths.stop("t/1")).toBe("/api/tournaments/t%2F1/stop");
  });

  it("names the query parameters of /api/usage as the Rust constants do", () => {
    expect([PERIOD_PARAM, ROUND_ID_PARAM, TOURNAMENT_ID_PARAM]).toEqual([
      "period",
      "round_id",
      "tournament_id",
    ]);
  });
});

describe("the query string of /api/usage", () => {
  it.each<[string, UsageScope, string]>([
    ["the current month", { period: "month" }, "/api/usage?period=month"],
    ["the latest round", { period: "round" }, "/api/usage?period=round"],
    [
      "the latest tournament",
      { period: "tournament" },
      "/api/usage?period=tournament",
    ],
    [
      "one round",
      { period: "round", roundId: ROUND },
      `/api/usage?period=round&round_id=${ROUND}`,
    ],
    [
      "one tournament",
      { period: "tournament", tournamentId: TOURNAMENT },
      `/api/usage?period=tournament&tournament_id=${TOURNAMENT}`,
    ],
    [
      "a round id left empty",
      { period: "round", roundId: "" },
      "/api/usage?period=round",
    ],
    [
      "a tournament id set to null",
      { period: "tournament", tournamentId: null },
      "/api/usage?period=tournament",
    ],
  ])("asks for %s", (_, scope, path) => {
    expect(apiPaths.usage(scope)).toBe(path);
  });

  it("encodes the id", () => {
    expect(usageSearch({ period: "round", roundId: "a&b=c" })).toBe(
      "period=round&round_id=a%26b%3Dc",
    );
  });

  it("is the UsageQuery the Rust serializer writes for the same scope", () => {
    const [month, round, tournament] = samples.UsageQuery;

    expect(toUsageQuery({ period: "month" })).toEqual(month);
    expect(toUsageQuery({ period: "round", roundId: ROUND })).toEqual(round);
    expect(
      toUsageQuery({ period: "tournament", tournamentId: TOURNAMENT }),
    ).toEqual(tournament);
  });

  it("cannot be given an id with another period", () => {
    // The referee answers `invalid_request` to these: they do not compile.
    // @ts-expect-error a round id with period=tournament
    apiPaths.usage({ period: "tournament", roundId: ROUND });
    // @ts-expect-error a tournament id with period=round
    apiPaths.usage({ period: "round", tournamentId: TOURNAMENT });
    // @ts-expect-error an id with period=month
    apiPaths.usage({ period: "month", roundId: ROUND });
    // @ts-expect-error no period
    apiPaths.usage({ roundId: ROUND });

    expectTypeOf(toUsageQuery).returns.toEqualTypeOf<UsageQuery>();
  });

  it("takes a period chosen at run time, without an id", () => {
    const pick = (period: UsagePeriod): UsageScope => ({ period });

    expect(apiPaths.usage(pick("month"))).toBe("/api/usage?period=month");
  });
});
