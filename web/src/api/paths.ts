/**
 * Paths of the read API, from the origin that serves the app: the mirror of
 * `common::read_api::paths` (`crates/common/src/read_api/paths.rs`).
 *
 * Every request of the app is built here and nowhere else. `paths.test.ts`
 * pins each path and the query string of `/api/usage` to the values the Rust
 * side tests.
 */
import type {
  RoundId,
  TournamentId,
  UsagePeriod,
  UsageQuery,
} from "../types/index.ts";

/** Prefix of every endpoint of the read API. */
export const API_BASE = "/api";

/** The `period` query parameter of `GET /api/usage`. */
export const PERIOD_PARAM = "period";

/** The `round_id` query parameter of `GET /api/usage`. */
export const ROUND_ID_PARAM = "round_id";

/** The `tournament_id` query parameter of `GET /api/usage`. */
export const TOURNAMENT_ID_PARAM = "tournament_id";

/**
 * What a usage report is about.
 *
 * The referee refuses an id given with another period (`invalid_request`),
 * so the combination cannot be written: `roundId` only exists next to
 * `period: "round"`, `tournamentId` only next to `period: "tournament"`.
 * An id left out, or `null`, asks for the latest round or tournament.
 */
export type UsageScope =
  | { period: "round"; roundId?: RoundId | null; tournamentId?: never }
  | {
      period: "tournament";
      tournamentId?: TournamentId | null;
      roundId?: never;
    }
  | { period: "month"; roundId?: never; tournamentId?: never };

/** The id a scope names, `null` for "the latest" and for the month. */
export function usageScopeId(scope: UsageScope): string | null {
  switch (scope.period) {
    case "round":
      return scope.roundId || null;
    case "tournament":
      return scope.tournamentId || null;
    case "month":
      return null;
  }
}

/** The scope as the `UsageQuery` of the contract. */
export function toUsageQuery(scope: UsageScope): UsageQuery {
  const id = usageScopeId(scope);
  return {
    period: scope.period satisfies UsagePeriod,
    round_id: scope.period === "round" ? id : null,
    tournament_id: scope.period === "tournament" ? id : null,
  };
}

/** The query string of `GET /api/usage`, without the `?`. */
export function usageSearch(scope: UsageScope): string {
  const query = toUsageQuery(scope);
  const search = new URLSearchParams({ [PERIOD_PARAM]: query.period });
  if (query.round_id !== null) {
    search.set(ROUND_ID_PARAM, query.round_id);
  }
  if (query.tournament_id !== null) {
    search.set(TOURNAMENT_ID_PARAM, query.tournament_id);
  }
  return search.toString();
}

export const apiPaths = {
  /** `GET`: the model catalogue. */
  models: `${API_BASE}/models`,

  /** `POST`: creates and starts a tournament. */
  tournaments: `${API_BASE}/tournaments`,

  /**
   * `GET`: the results of `tournamentId` and of the other tournaments of its
   * series.
   */
  results: (tournamentId: TournamentId): string =>
    `${API_BASE}/tournaments/${encodeURIComponent(tournamentId)}/results`,

  /** `POST`: stops `tournamentId` while it runs. */
  stop: (tournamentId: TournamentId): string =>
    `${API_BASE}/tournaments/${encodeURIComponent(tournamentId)}/stop`,

  /** `GET`: the log of `roundId`. */
  log: (roundId: RoundId): string =>
    `${API_BASE}/rounds/${encodeURIComponent(roundId)}/log`,

  /** `GET`: a usage report, with the parameters of its scope. */
  usage: (scope: UsageScope): string =>
    `${API_BASE}/usage?${usageSearch(scope)}`,
} as const;
