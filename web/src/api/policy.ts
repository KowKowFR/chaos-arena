/**
 * The policy of the API layer: what is retried, how long an answer stays
 * fresh, what is refetched and when. Decided once, here; the hooks apply it
 * and take no option that could change it.
 *
 * # Retries
 *
 * | Failure | Attempts after the first |
 * | --- | --- |
 * | `unreachable`, `timeout` | {@link MAX_RETRIES_UNREACHABLE}, after 1 s then 2 s |
 * | `server` (the referee's own 5xx) | {@link MAX_RETRIES_SERVER}, after 1 s |
 * | `not_found`, `rejected`, `invalid_response`, `aborted` | none: the same request gets the same answer |
 * | creating a tournament, whatever the failure | none: the request is not idempotent |
 *
 * An unreachable referee is therefore reported about three seconds after
 * the first attempt, not at once and not after a minute.
 *
 * # Freshness
 *
 * | Query | Fresh for | Polled |
 * | --- | --- | --- |
 * | models | {@link CATALOGUE_STALE_MS} | no |
 * | results, every matchup over | {@link SETTLED_STALE_MS} | no |
 * | results, a matchup running | never | every {@link LIVE_POLL_MS} |
 * | round log, round finished | {@link SETTLED_STALE_MS} | no |
 * | round log, round being played | never | every {@link LIVE_POLL_MS} |
 * | usage, tournament in scope running | never | every {@link USAGE_POLL_MS} |
 * | usage, otherwise | {@link USAGE_STALE_MS} | no |
 *
 * Settled data is not kept for ever on purpose: the results of a finished
 * tournament gain a matchup when another tournament joins its series, and a
 * finished round gains its analysis.
 *
 * A stale query is refetched when a screen mounts it, when the window gets
 * the focus back and when the network comes back; a fresh one is not. Polling
 * stops while the tab is hidden and goes on after a failed refresh, so a
 * screen left open recovers by itself when the referee is back.
 *
 * Requests are always attempted, whatever the browser thinks of the network
 * (`networkMode: "always"`): a referee on `localhost` answers on a laptop
 * that is offline, and a query that waits for a network it does not need
 * would load for ever without an error.
 */
import type {
  RoundLog,
  TournamentResults,
  UsageReport,
} from "../types/index.ts";
import type { ApiError } from "./error.ts";

export const MAX_RETRIES_UNREACHABLE = 2;
export const MAX_RETRIES_SERVER = 1;

/** Wait before the first retry; doubles for the next one. */
export const RETRY_BASE_MS = 1_000;
export const RETRY_MAX_MS = 4_000;

export const CATALOGUE_STALE_MS = 5 * 60_000;
export const SETTLED_STALE_MS = 5 * 60_000;
export const USAGE_STALE_MS = 30_000;

export const LIVE_POLL_MS = 5_000;
export const USAGE_POLL_MS = 10_000;

/**
 * Whether a read that failed `failureCount + 1` times is attempted again.
 * `failureCount` is `0` after the first failure.
 */
export function shouldRetryRead(
  failureCount: number,
  error: ApiError,
): boolean {
  switch (error.kind) {
    case "unreachable":
    case "timeout":
      return failureCount < MAX_RETRIES_UNREACHABLE;
    case "server":
      return failureCount < MAX_RETRIES_SERVER;
    case "not_found":
    case "rejected":
    case "invalid_response":
    case "aborted":
      return false;
  }
}

/** Wait before retry number `attempt`, starting at `0`. */
export function retryDelayMs(attempt: number): number {
  return Math.min(RETRY_MAX_MS, RETRY_BASE_MS * 2 ** attempt);
}

// The three questions below are asked of data that passed the shallow check
// of `shape.ts` only, so they read what is inside defensively.

/** Whether one of the matchups is still being played. */
export function hasRunningMatchup(
  results: TournamentResults | undefined,
): boolean {
  return (
    results?.matchups.some(
      (matchup) => matchup?.tournament?.status === "running",
    ) ?? false
  );
}

/** Whether the round of the log is still being played. */
export function isRoundInPlay(log: RoundLog | undefined): boolean {
  const phase = log?.summary?.round?.phase;
  return phase !== undefined && phase !== "finished";
}

/** Whether the tournament the report is about is still being played. */
export function isUsageMoving(report: UsageReport | undefined): boolean {
  return report?.tournament?.status === "running";
}
