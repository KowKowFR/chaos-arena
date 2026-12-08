import type { UseQueryResult } from "@tanstack/react-query";
import type { ApiError } from "./error.ts";

/**
 * What a screen shows for a query, as one value. A query is in exactly one
 * of these states:
 *
 * | `status` | When | What to show |
 * | --- | --- | --- |
 * | `idle` | Nothing is requested: the hook was given no id | what the screen shows without a selection |
 * | `loading` | No data yet, a request is under way. `retrying` once an attempt failed and another one follows | `LoadingState` |
 * | `error` | No data, and the request failed for good | `ApiErrorState` |
 * | `ready` | There is data. `refreshError` when the latest refresh failed: the data is then the last one loaded, at `updatedAt` | the data, under a `StaleNotice` when `refreshError` is set |
 *
 * Data wins over an error: once something was loaded it stays on screen
 * while the referee is away, flagged as old, instead of being replaced by an
 * error.
 */
export type QueryViewState<T> =
  | { status: "idle" }
  | { status: "loading"; retrying: boolean }
  | { status: "error"; error: ApiError }
  | {
      status: "ready";
      data: T;
      refreshError: ApiError | null;
      /** A refresh is under way. */
      refreshing: boolean;
      /** When the data was loaded, on the `Date.now()` clock. */
      updatedAt: number;
    };

/** The state of `query`, by the rules of {@link QueryViewState}. */
export function viewOf<T>(
  query: UseQueryResult<T, ApiError>,
): QueryViewState<T> {
  if (query.data !== undefined) {
    return {
      status: "ready",
      data: query.data,
      refreshError: query.error,
      refreshing: query.isFetching,
      updatedAt: query.dataUpdatedAt,
    };
  }
  if (query.error !== null) {
    return { status: "error", error: query.error };
  }
  if (query.fetchStatus === "idle") {
    return { status: "idle" };
  }
  return { status: "loading", retrying: query.failureCount > 0 };
}

/** `14:07`: the local time of `ms` (`Date.now()` clock), on 24 hours. */
export function clockTime(ms: number): string {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
