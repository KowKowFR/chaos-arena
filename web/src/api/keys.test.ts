import { matchQuery, QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { apiKeys } from "./keys.ts";

const TOURNAMENT = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
const ROUND = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

describe("apiKeys", () => {
  it("builds one key per query", () => {
    expect(apiKeys.models()).toEqual(["api", "models"]);
    expect(apiKeys.results(TOURNAMENT)).toEqual(["api", "results", TOURNAMENT]);
    expect(apiKeys.log(ROUND)).toEqual(["api", "log", ROUND]);
    expect(apiKeys.usage({ period: "month" })).toEqual([
      "api",
      "usage",
      "month",
      null,
    ]);
    expect(apiKeys.usage({ period: "round", roundId: ROUND })).toEqual([
      "api",
      "usage",
      "round",
      ROUND,
    ]);
    expect(apiKeys.createTournament()).toEqual(["api", "create-tournament"]);
    expect(apiKeys.stopTournament()).toEqual(["api", "stop-tournament"]);
  });

  it("gives the same key to the same report, however the latest is asked for", () => {
    expect(apiKeys.usage({ period: "tournament" })).toEqual(
      apiKeys.usage({ period: "tournament", tournamentId: null }),
    );
    expect(apiKeys.usage({ period: "round", roundId: "" })).toEqual(
      apiKeys.usage({ period: "round" }),
    );
  });

  it("tells the periods apart", () => {
    expect(apiKeys.usage({ period: "round" })).not.toEqual(
      apiKeys.usage({ period: "tournament" }),
    );
  });

  it("puts every query under the group an invalidation names", () => {
    const client = new QueryClient();
    const cache = client.getQueryCache();
    const query = (queryKey: readonly unknown[]) =>
      cache.build(client, { queryKey });

    const results = query(apiKeys.results(TOURNAMENT));
    const log = query(apiKeys.log(ROUND));
    const usage = query(apiKeys.usage({ period: "round", roundId: ROUND }));
    const models = query(apiKeys.models());

    expect(matchQuery({ queryKey: apiKeys.allResults() }, results)).toBe(true);
    expect(matchQuery({ queryKey: apiKeys.allLogs() }, log)).toBe(true);
    expect(matchQuery({ queryKey: apiKeys.allUsage() }, usage)).toBe(true);
    expect(matchQuery({ queryKey: apiKeys.allUsage() }, results)).toBe(false);
    for (const each of [results, log, usage, models]) {
      expect(matchQuery({ queryKey: apiKeys.all }, each)).toBe(true);
    }
  });
});
