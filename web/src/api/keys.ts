import type { RoundId, TournamentId } from "../types/index.ts";
import { usageScopeId, type UsageScope } from "./paths.ts";

/**
 * The key of every query of the read API. Keys are built here and nowhere
 * else: a key written by hand in a screen would not be found by an
 * invalidation.
 *
 * ```text
 * ["api"]                                 everything below
 * ["api", "models"]
 * ["api", "results"]                      every results query
 * ["api", "results", tournamentId]
 * ["api", "log"]                          every round log
 * ["api", "log", roundId]
 * ["api", "usage"]                        every usage report
 * ["api", "usage", period, id]            id: null for the latest, and for the month
 * ["api", "create-tournament"]            the mutations
 * ["api", "stop-tournament"]
 * ```
 *
 * To refresh after an event of the live stream, invalidate the narrowest
 * group that covers it:
 * `queryClient.invalidateQueries({ queryKey: apiKeys.results(id) })`.
 */
export const apiKeys = {
  all: ["api"] as const,

  models: () => ["api", "models"] as const,

  allResults: () => ["api", "results"] as const,
  results: (tournamentId: TournamentId | null) =>
    ["api", "results", tournamentId] as const,

  allLogs: () => ["api", "log"] as const,
  log: (roundId: RoundId | null) => ["api", "log", roundId] as const,

  allUsage: () => ["api", "usage"] as const,
  usage: (scope: UsageScope) =>
    ["api", "usage", scope.period, usageScopeId(scope)] as const,

  createTournament: () => ["api", "create-tournament"] as const,
  stopTournament: () => ["api", "stop-tournament"] as const,
};
