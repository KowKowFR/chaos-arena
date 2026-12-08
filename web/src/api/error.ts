import type { ErrorCode } from "../types/index.ts";

/**
 * Why a request to the referee produced no usable answer. Every failure of
 * the API layer is one of these, whatever went wrong underneath:
 *
 * | Kind | What happened | Retried |
 * | --- | --- | --- |
 * | `unreachable` | Nothing answered for the referee: the network failed, or something in front of it answered a 5xx without the referee's error body (the dev proxy's 502 when the referee is not running, a gateway's HTML page) | yes |
 * | `timeout` | No complete answer in time; the request was given up | yes |
 * | `server` | The referee answered a 5xx with its error body (`internal`) | once |
 * | `not_found` | 404: the tournament, the round or the route does not exist | no |
 * | `rejected` | Any other 4xx: the referee refused the request (`invalid_request`, `invalid_config`, `tournament_running`, `series_full`, ...) | no |
 * | `invalid_response` | A 2xx whose body is not JSON, or not the object the endpoint returns: another server answered, or another version of the referee | no |
 * | `aborted` | The caller cancelled the request. Never shown: the query that made it is gone | no |
 *
 * The kind follows from the HTTP status alone, so a code this build does not
 * know (the set is open) still lands in the right one.
 */
export type ApiErrorKind =
  | "unreachable"
  | "timeout"
  | "server"
  | "not_found"
  | "rejected"
  | "invalid_response"
  | "aborted";

export type ApiErrorInit = {
  kind: ApiErrorKind;
  method: string;
  /** Path and query string of the request. */
  path: string;
  /** HTTP status of the answer; `null` when there was none. */
  status?: number | null;
  /** `error.code` of the referee's error body; `null` without such a body. */
  code?: ErrorCode | null;
  /** `error.message` of the referee's error body, written for people. */
  refereeMessage?: string | null;
  /** What exactly was wrong, for a developer. */
  detail?: string | null;
  cause?: unknown;
};

const SUMMARY: Record<ApiErrorKind, string> = {
  unreachable: "the referee is not reachable",
  timeout: "no answer in time",
  server: "the referee failed",
  not_found: "not found",
  rejected: "refused by the referee",
  invalid_response: "unexpected answer",
  aborted: "cancelled",
};

/**
 * The one error of the API layer: what every query and mutation fails with
 * (it is registered as the default error type of TanStack Query in
 * `client.ts`).
 *
 * Screens do not read it to pick a message: `ApiErrorState` and `QueryView`
 * do that, the same way everywhere. Read `code` when a screen reacts to one
 * precise refusal (`error.code === "tournament_running"`).
 */
export class ApiError extends Error {
  readonly kind: ApiErrorKind;
  readonly method: string;
  readonly path: string;
  readonly status: number | null;
  readonly code: ErrorCode | null;
  readonly refereeMessage: string | null;
  readonly detail: string | null;

  constructor(init: ApiErrorInit) {
    const status = init.status ?? null;
    const facts = [
      status === null ? null : `HTTP ${status}`,
      init.code ?? null,
      init.detail ?? null,
    ].filter((fact) => fact !== null);
    super(
      `${init.method} ${init.path}: ${[SUMMARY[init.kind], ...facts].join(", ")}`,
      { cause: init.cause },
    );
    this.name = "ApiError";
    this.kind = init.kind;
    this.method = init.method;
    this.path = init.path;
    this.status = status;
    this.code = init.code ?? null;
    this.refereeMessage = init.refereeMessage ?? null;
    this.detail = init.detail ?? null;
  }

  /** Whether asking again, unchanged, can give another answer. */
  get isTransient(): boolean {
    return (
      this.kind === "unreachable" ||
      this.kind === "timeout" ||
      this.kind === "server"
    );
  }
}

export function isApiError(value: unknown): value is ApiError {
  return value instanceof ApiError;
}

/**
 * The kind of an answer that is not a 2xx. `fromReferee` says whether the
 * body was the referee's error body.
 */
export function kindOfStatus(
  status: number,
  fromReferee: boolean,
): ApiErrorKind {
  if (status === 404) {
    return "not_found";
  }
  if (status >= 400 && status < 500) {
    return "rejected";
  }
  if (status >= 500) {
    // The referee always explains itself. A bare 5xx comes from whatever
    // stands in front of it and could not reach it.
    return fromReferee ? "server" : "unreachable";
  }
  // 1xx and 3xx never reach the caller of `fetch` in a browser.
  return "invalid_response";
}
