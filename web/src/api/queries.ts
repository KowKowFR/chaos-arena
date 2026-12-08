/**
 * The hooks of the read API: one per endpoint, typed by the generated
 * bindings, all under the policy of `policy.ts`. They take no options, so
 * no screen can drift from that policy.
 *
 * A hook returns the plain result of TanStack Query, with `error` typed as
 * {@link ApiError}. Hand it to `QueryView` (or to `viewOf`) rather than
 * reading `isPending` and `isError` by hand: that is what keeps the
 * loading, empty and error states the same on every screen.
 *
 * The `...Query()` functions are the options behind the hooks, for a caller
 * that is not a component: `queryClient.prefetchQuery(modelsQuery())`,
 * `queryClient.getQueryData(resultsQuery(id).queryKey)`.
 */
import {
  queryOptions,
  skipToken,
  useMutation,
  useQuery,
  useQueryClient,
  type UseMutationResult,
  type UseQueryResult,
} from "@tanstack/react-query";
import type {
  ModelCatalogue,
  RoundId,
  RoundLog,
  Tournament,
  TournamentConfig,
  TournamentId,
  TournamentResults,
  UsageReport,
} from "../types/index.ts";
import { transportOf } from "./client.ts";
import {
  createTournament,
  fetchModels,
  fetchResults,
  fetchRoundLog,
  fetchUsage,
  stopTournament,
} from "./endpoints.ts";
import type { ApiError } from "./error.ts";
import { apiKeys } from "./keys.ts";
import type { UsageScope } from "./paths.ts";
import {
  CATALOGUE_STALE_MS,
  LIVE_POLL_MS,
  SETTLED_STALE_MS,
  USAGE_POLL_MS,
  USAGE_STALE_MS,
  hasRunningMatchup,
  isRoundInPlay,
  isUsageMoving,
} from "./policy.ts";

/**
 * An id a screen may not have yet: a URL parameter left out, a store that
 * is still empty. `null`, `undefined` and `""` all mean "none".
 */
export type MaybeId<Id extends string> = Id | null | undefined;

export function modelsQuery() {
  return queryOptions({
    queryKey: apiKeys.models(),
    queryFn: ({ signal, client }) =>
      fetchModels({ signal, fetch: transportOf(client) }),
    staleTime: CATALOGUE_STALE_MS,
  });
}

export function resultsQuery(tournamentId: MaybeId<TournamentId>) {
  return queryOptions({
    queryKey: apiKeys.results(tournamentId || null),
    queryFn: tournamentId
      ? ({ signal, client }) =>
          fetchResults(tournamentId, { signal, fetch: transportOf(client) })
      : skipToken,
    staleTime: (query) =>
      hasRunningMatchup(query.state.data) ? 0 : SETTLED_STALE_MS,
    refetchInterval: (query) =>
      hasRunningMatchup(query.state.data) ? LIVE_POLL_MS : false,
  });
}

export function roundLogQuery(roundId: MaybeId<RoundId>) {
  return queryOptions({
    queryKey: apiKeys.log(roundId || null),
    queryFn: roundId
      ? ({ signal, client }) =>
          fetchRoundLog(roundId, { signal, fetch: transportOf(client) })
      : skipToken,
    staleTime: (query) =>
      isRoundInPlay(query.state.data) ? 0 : SETTLED_STALE_MS,
    refetchInterval: (query) =>
      isRoundInPlay(query.state.data) ? LIVE_POLL_MS : false,
  });
}

export function usageQuery(scope: UsageScope) {
  return queryOptions({
    queryKey: apiKeys.usage(scope),
    queryFn: ({ signal, client }) =>
      fetchUsage(scope, { signal, fetch: transportOf(client) }),
    staleTime: (query) =>
      isUsageMoving(query.state.data) ? 0 : USAGE_STALE_MS,
    refetchInterval: (query) =>
      isUsageMoving(query.state.data) ? USAGE_POLL_MS : false,
  });
}

/**
 * `GET /api/models`: the models, the connections and the default
 * configuration the New match screen starts from.
 */
export function useModels(): UseQueryResult<ModelCatalogue, ApiError> {
  return useQuery(modelsQuery());
}

/**
 * `GET /api/tournaments/{id}/results`: the tournament and the other
 * tournaments of its series. Refreshed every few seconds while one of them
 * is running.
 *
 * Without an id nothing is requested and the query stays idle: pass the URL
 * parameter as it comes.
 */
export function useTournamentResults(
  tournamentId: MaybeId<TournamentId>,
): UseQueryResult<TournamentResults, ApiError> {
  return useQuery(resultsQuery(tournamentId));
}

/**
 * `GET /api/rounds/{id}/log`: one round, step by step. Refreshed every few
 * seconds while the round is being played, during which it holds Blue's
 * steps only.
 *
 * Without an id nothing is requested and the query stays idle.
 */
export function useRoundLog(
  roundId: MaybeId<RoundId>,
): UseQueryResult<RoundLog, ApiError> {
  return useQuery(roundLogQuery(roundId));
}

/**
 * `GET /api/usage`: the usage report of a round, a tournament or the
 * current month. Refreshed every ten seconds while its tournament runs.
 *
 * The report is a snapshot. A screen that also follows the live stream uses
 * `useUsageWithLive` instead, which adds the calls made since.
 */
export function useUsage(
  scope: UsageScope,
): UseQueryResult<UsageReport, ApiError> {
  return useQuery(usageQuery(scope));
}

/**
 * `POST /api/tournaments`: creates a tournament and starts it at once.
 *
 * ```tsx
 * const create = useCreateTournament();
 * create.mutate(config, { onSuccess: () => navigate(paths.live) });
 * // create.isPending: the launch button is busy.
 * // create.error: <ApiErrorState error={create.error} action="write" />.
 * ```
 *
 * The request is not idempotent: it is sent once and never retried, and two
 * creations are sent one after the other, never together. After a failure
 * without an answer (`timeout`, `unreachable`) the tournament may exist all
 * the same, which `ApiErrorState` says when it is given `action="write"`.
 *
 * On success every results query and every usage report is marked stale:
 * "the latest tournament" changed, and a series may have gained a matchup.
 */
export function useCreateTournament(): UseMutationResult<
  Tournament,
  ApiError,
  TournamentConfig
> {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: apiKeys.createTournament(),
    mutationFn: (config, { client }) =>
      createTournament(config, { fetch: transportOf(client) }),
    scope: { id: "create-tournament" },
    // Not awaited: the caller's `onSuccess` (going to the Live screen) does
    // not wait for these refetches.
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: apiKeys.allResults() });
      void queryClient.invalidateQueries({ queryKey: apiKeys.allUsage() });
    },
  });
}

/** `report` with `tournament` in place of the one of the same id. */
function usageWith(
  report: UsageReport | undefined,
  tournament: Tournament,
): UsageReport | undefined {
  return report?.tournament?.id === tournament.id
    ? { ...report, tournament }
    : report;
}

/** `results` with `tournament` in place of the matchup of the same id. */
function resultsWith(
  results: TournamentResults | undefined,
  tournament: Tournament,
): TournamentResults | undefined {
  if (!results?.matchups.some((m) => m?.tournament?.id === tournament.id)) {
    return results;
  }
  return {
    ...results,
    matchups: results.matchups.map((matchup) =>
      matchup?.tournament?.id === tournament.id
        ? { ...matchup, tournament }
        : matchup,
    ),
  };
}

/**
 * `POST /api/tournaments/{id}/stop`: stops a tournament while it runs. The
 * round being played ends at once as `stopped`, its fault is removed, and
 * no other round starts.
 *
 * ```tsx
 * const stop = useStopTournament();
 * stop.mutate(tournament.id);
 * // stop.isPending: the button is busy.
 * // stop.error: <ApiErrorState error={stop.error} action="write" />.
 * ```
 *
 * It is sent once and never retried by itself. Sending it again by hand is
 * harmless: the referee answers a tournament that is already stopped as it
 * is.
 *
 * On success the tournament the referee answered replaces the one of the
 * same id in every cached usage report and results, so that every screen
 * says at once that it is stopped; those queries and the round logs are
 * then marked stale, for the round that ended with it.
 */
export function useStopTournament(): UseMutationResult<
  Tournament,
  ApiError,
  TournamentId
> {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: apiKeys.stopTournament(),
    mutationFn: (tournamentId, { client }) =>
      stopTournament(tournamentId, { fetch: transportOf(client) }),
    scope: { id: "stop-tournament" },
    onSuccess: (tournament) => {
      queryClient.setQueriesData<UsageReport>(
        { queryKey: apiKeys.allUsage() },
        (report) => usageWith(report, tournament),
      );
      queryClient.setQueriesData<TournamentResults>(
        { queryKey: apiKeys.allResults() },
        (results) => resultsWith(results, tournament),
      );
      // Not awaited, like the refetches after a creation.
      void queryClient.invalidateQueries({ queryKey: apiKeys.allResults() });
      void queryClient.invalidateQueries({ queryKey: apiKeys.allUsage() });
      void queryClient.invalidateQueries({ queryKey: apiKeys.allLogs() });
    },
  });
}
