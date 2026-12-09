// The referee's REST API (docs/read-api.md), for the screens.
//
// Screens import from here: a hook per endpoint, `QueryView` to show its
// result, `ApiErrorState` for the error of the mutation. The policy (retries,
// freshness, polling) is in `policy.ts`, the wire format in `http.ts` and
// `paths.ts`, the live combination of usage in `liveUsage.ts`. Tests use
// `fakeApi.ts` with `renderApp` or `apiWrapper` (src/test/renderApp.tsx).
export {
  useCreateTournament,
  useModels,
  useRoundLog,
  useStopTournament,
  useTournamentResults,
  useUsage,
  modelsQuery,
  resultsQuery,
  roundLogQuery,
  usageQuery,
} from "./queries.ts";
export type { MaybeId } from "./queries.ts";
export { useUsageWithLive } from "./useUsageWithLive.ts";
export { withLiveUsage, MAX_REPORT_RECENT_CALLS } from "./liveUsage.ts";
export type { LiveCall, RoundTournaments } from "./liveUsage.ts";
export { QueryView } from "./QueryView.tsx";
export { ApiErrorState } from "./ApiErrorState.tsx";
export { viewOf } from "./view.ts";
export type { QueryViewState } from "./view.ts";
export { describeApiError } from "./describeError.ts";
export type { ApiAction, ApiErrorDescription } from "./describeError.ts";
export { ApiError, isApiError } from "./error.ts";
export type { ApiErrorKind } from "./error.ts";
export { apiKeys } from "./keys.ts";
export { apiPaths, toUsageQuery } from "./paths.ts";
export type { UsageScope } from "./paths.ts";
export { ApiProvider } from "./ApiProvider.tsx";
export { createApiQueryClient } from "./client.ts";
