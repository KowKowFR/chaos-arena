// The six endpoints of the read API (docs/read-api.md), one function each.
// Screens use the hooks of `queries.ts`; these are the requests underneath.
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
import { apiRequest, type RequestOptions } from "./http.ts";
import { apiPaths, type UsageScope } from "./paths.ts";
import {
  modelCatalogueShape,
  roundLogShape,
  tournamentResultsShape,
  tournamentShape,
  usageReportShape,
} from "./shapes.ts";

/**
 * Longest wait for the answer to a creation: the referee starts the
 * tournament before it answers.
 */
export const CREATE_TIMEOUT_MS = 30_000;

/** `GET /api/models`. */
export function fetchModels(
  options: RequestOptions = {},
): Promise<ModelCatalogue> {
  return apiRequest({
    method: "GET",
    path: apiPaths.models,
    expect: modelCatalogueShape,
    ...options,
  });
}

/**
 * `POST /api/tournaments`. Not idempotent: it takes no abort signal, so a
 * creation is never cancelled half-way by a screen that goes away.
 */
export function createTournament(
  config: TournamentConfig,
  { fetch }: Pick<RequestOptions, "fetch"> = {},
): Promise<Tournament> {
  return apiRequest({
    method: "POST",
    path: apiPaths.tournaments,
    body: config,
    expect: tournamentShape,
    timeoutMs: CREATE_TIMEOUT_MS,
    fetch,
  });
}

/**
 * Longest wait for the answer to a stop: the referee ends the round being
 * played and records it before it answers.
 */
export const STOP_TIMEOUT_MS = 30_000;

/**
 * `POST /api/tournaments/{id}/stop`. It changes the game, so like a creation
 * it takes no abort signal. Sending it again is harmless: the referee answers
 * a tournament that is already stopped as it is.
 */
export function stopTournament(
  tournamentId: TournamentId,
  { fetch }: Pick<RequestOptions, "fetch"> = {},
): Promise<Tournament> {
  return apiRequest({
    method: "POST",
    path: apiPaths.stop(tournamentId),
    expect: tournamentShape,
    timeoutMs: STOP_TIMEOUT_MS,
    fetch,
  });
}

/** `GET /api/tournaments/{id}/results`. */
export function fetchResults(
  tournamentId: TournamentId,
  options: RequestOptions = {},
): Promise<TournamentResults> {
  return apiRequest({
    method: "GET",
    path: apiPaths.results(tournamentId),
    expect: tournamentResultsShape,
    ...options,
  });
}

/** `GET /api/rounds/{id}/log`. */
export function fetchRoundLog(
  roundId: RoundId,
  options: RequestOptions = {},
): Promise<RoundLog> {
  return apiRequest({
    method: "GET",
    path: apiPaths.log(roundId),
    expect: roundLogShape,
    ...options,
  });
}

/** `GET /api/usage`. */
export function fetchUsage(
  scope: UsageScope,
  options: RequestOptions = {},
): Promise<UsageReport> {
  return apiRequest({
    method: "GET",
    path: apiPaths.usage(scope),
    expect: usageReportShape,
    ...options,
  });
}
