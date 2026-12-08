/**
 * The HTTP client of the read API: one request, one typed answer or one
 * {@link ApiError}. Nothing else in the app sends a request to the referee's
 * REST API.
 */
import { ApiError, kindOfStatus, type ApiErrorInit } from "./error.ts";
import { matches, mismatch, type ResponseShape } from "./shape.ts";
import { errorDetailShape } from "./shapes.ts";

/** Longest wait for the complete answer of a read, body included. */
export const READ_TIMEOUT_MS = 10_000;

/**
 * The part of `fetch` the client uses. The app sends its requests with the
 * browser's; tests give the query client the fake of `fakeApi.ts`.
 */
export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

/** The browser's `fetch`, looked up when a request is sent. */
export const browserFetch: Fetch = (url, init) => fetch(url, init);

/** How one request is sent. */
export type RequestOptions = {
  /** Cancels the request: the abort signal of the query. */
  signal?: AbortSignal;
  /** Sends the request. Defaults to {@link browserFetch}. */
  fetch?: Fetch;
};

export type ApiRequest<T> = RequestOptions & {
  method: "GET" | "POST";
  /** Path and query string, from `apiPaths`. */
  path: string;
  /** Sent as JSON. */
  body?: unknown;
  /** What the body of a 2xx must look like. */
  expect: ResponseShape<T>;
  /** Longest wait for the complete answer, body included. */
  timeoutMs?: number;
};

type Json = { ok: true; value: unknown } | { ok: false };

function parseJson(text: string): Json {
  try {
    return { ok: true, value: JSON.parse(text) };
  } catch {
    return { ok: false };
  }
}

/** The `error` of the referee's error body, when `value` is one. */
function errorDetailOf(value: unknown) {
  if (typeof value !== "object" || value === null || !("error" in value)) {
    return null;
  }
  return matches(value.error, errorDetailShape) ? value.error : null;
}

/** What the body is, when it is not JSON. */
function describeBody(response: Response, text: string): string {
  if (text.trim() === "") {
    return "empty body";
  }
  const type = response.headers.get("content-type")?.split(";")[0]?.trim();
  return type ? `not JSON (${type})` : "not JSON";
}

/**
 * Sends one request to the referee and returns the decoded answer.
 *
 * Rejects with an {@link ApiError} and with nothing else. A network
 * failure, a timeout, a cancellation, an error status with or without the
 * referee's error body, and a 2xx that is not the expected object each have
 * their kind (see `error.ts`).
 */
export async function apiRequest<T>({
  method,
  path,
  body,
  expect,
  signal,
  fetch: send = browserFetch,
  timeoutMs = READ_TIMEOUT_MS,
}: ApiRequest<T>): Promise<T> {
  const fail = (init: Omit<ApiErrorInit, "method" | "path">) =>
    new ApiError({ method, path, ...init });

  if (signal?.aborted) {
    throw fail({ kind: "aborted" });
  }

  // One signal for the request, aborted by the caller or by the timeout. The
  // timer runs until the body is read: headers that arrive in time, followed
  // by a body that never ends, are a timeout too.
  const controller = new AbortController();
  let timedOut = false;
  const cancel = () => controller.abort();
  signal?.addEventListener("abort", cancel, { once: true });
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);

  let response: Response;
  let text: string;
  try {
    response = await send(path, {
      method,
      headers:
        body === undefined
          ? { Accept: "application/json" }
          : { Accept: "application/json", "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: controller.signal,
    });
    text = await response.text();
  } catch (cause) {
    if (timedOut) {
      throw fail({
        kind: "timeout",
        detail: `no answer after ${timeoutMs} ms`,
        cause,
      });
    }
    if (signal?.aborted) {
      throw fail({ kind: "aborted", cause });
    }
    throw fail({ kind: "unreachable", detail: "network error", cause });
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener("abort", cancel);
  }

  const { status } = response;
  const json = parseJson(text);

  if (!response.ok) {
    const detail = json.ok ? errorDetailOf(json.value) : null;
    throw fail({
      kind: kindOfStatus(status, detail !== null),
      status,
      code: detail?.code ?? null,
      refereeMessage: detail?.message ?? null,
      detail: detail === null ? "no error body from the referee" : null,
    });
  }
  if (!json.ok) {
    throw fail({
      kind: "invalid_response",
      status,
      detail: describeBody(response, text),
    });
  }
  const problem = mismatch(json.value, expect);
  if (problem !== null) {
    throw fail({ kind: "invalid_response", status, detail: problem });
  }
  return json.value as T;
}
