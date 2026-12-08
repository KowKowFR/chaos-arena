/**
 * A fake referee for tests: canned answers to the requests of the API
 * layer, without a server and without stubbing `fetch`. Not part of the
 * app.
 *
 * ```tsx
 * const api = fakeApi({ results: answer.json(samples.TournamentResults[0]) });
 * renderApp(resultsPath(TOURNAMENT), { api });
 * expect(await screen.findByText("...")).toBeInTheDocument();
 * expect(api.requestsTo("results")).toHaveLength(1);
 * ```
 *
 * `renderApp(path, { api })` renders the real app on a query client that
 * sends its requests to the fake; `apiWrapper(api)` does the same for
 * `render` and `renderHook`. Both are in `src/test/renderApp.tsx`. Every
 * call creates a new client, so no answer is cached from one test to the
 * next.
 *
 * A request with no canned answer gets the referee's `404 not_found`, whose
 * message names the request: a screen shows it, so a missing answer is
 * visible in the output of the failing test.
 */
import { samples } from "../types/generated/samples.ts";
import type { ErrorCode } from "../types/index.ts";
import type { Fetch } from "./http.ts";
import { API_BASE } from "./paths.ts";

/** The six endpoints of the read API. */
export type Endpoint =
  | "models"
  | "createTournament"
  | "stopTournament"
  | "results"
  | "log"
  | "usage";

/** A request the fake received. */
export type FakeRequest = {
  /** `null` when the path is not an endpoint of the read API. */
  endpoint: Endpoint | null;
  method: string;
  /** Path and query string, as sent. */
  url: string;
  /**
   * The id in the path: the tournament of `stopTournament` and `results`, the
   * round of `log`.
   */
  id: string | null;
  /** The query string. */
  search: URLSearchParams;
  /** The body, parsed from JSON. `undefined` without a body. */
  body: unknown;
  /** Aborted when the request is cancelled. */
  signal: AbortSignal | null;
};

/** What the fake answers to one request. Build it with {@link answer}. */
export type Answer =
  | {
      type: "response";
      status: number;
      body: string;
      contentType: string | null;
    }
  | { type: "network-error" }
  | { type: "held"; wait: (signal: AbortSignal | null) => Promise<Answer> };

/** An answer that waits until the test gives the real one. */
export type HeldAnswer = Extract<Answer, { type: "held" }> & {
  /** Answers every waiting request with `answer`, and every later one. */
  release(answer: Answer): void;
};

/**
 * How an endpoint answers: one answer for every request, a list used in
 * order (the last one repeats), or a function of the request.
 */
export type AnswerSpec =
  Answer | readonly Answer[] | ((request: FakeRequest) => Answer);

/** HTTP status of each code of the contract (docs/read-api.md, Errors). */
const STATUS_OF_CODE: Readonly<Record<string, number>> = {
  invalid_request: 400,
  not_found: 404,
  tournament_not_found: 404,
  round_not_found: 404,
  method_not_allowed: 405,
  tournament_running: 409,
  tournament_not_running: 409,
  series_full: 409,
  invalid_config: 422,
  internal: 500,
};

function abortError(): DOMException {
  return new DOMException("The operation was aborted.", "AbortError");
}

function held(): HeldAnswer {
  let released: Answer | null = null;
  const waiting = new Set<(answer: Answer) => void>();
  return {
    type: "held",
    wait: (signal) =>
      released !== null
        ? Promise.resolve(released)
        : new Promise<Answer>((resolve, reject) => {
            waiting.add(resolve);
            signal?.addEventListener("abort", () => {
              waiting.delete(resolve);
              reject(abortError());
            });
          }),
    release(answer) {
      released = answer;
      waiting.forEach((resolve) => resolve(answer));
      waiting.clear();
    },
  };
}

/** The answers the fake can give: one per situation a screen must handle. */
export const answer = {
  /** A JSON body: a success with a sample, by default. */
  json(body: unknown, status = 200): Answer {
    return {
      type: "response",
      status,
      body: JSON.stringify(body),
      contentType: "application/json",
    };
  },

  /**
   * The referee's error body for `code`, with the status the contract gives
   * it. A code outside the contract needs its `status`.
   */
  refereeError(
    code: ErrorCode,
    {
      message = `${code} (canned answer)`,
      status = STATUS_OF_CODE[code],
    }: { message?: string; status?: number } = {},
  ): Answer {
    if (status === undefined) {
      throw new Error(`answer.refereeError: give the status of "${code}"`);
    }
    return answer.json({ error: { code, message } }, status);
  },

  /**
   * What the Vite dev server answers when the referee is not running: a 502
   * with an empty body.
   */
  unreachable(): Answer {
    return answer.text("", { status: 502, contentType: "text/plain" });
  },

  /** A gateway in front of the referee failed: its own HTML error page. */
  gatewayPage(status = 502): Answer {
    return answer.text(
      `<html><body><h1>${status} Bad Gateway</h1></body></html>`,
      { status, contentType: "text/html" },
    );
  },

  /** The request never got an answer: `fetch` rejects. */
  networkError(): Answer {
    return { type: "network-error" };
  },

  /**
   * Any body, exactly as given: an HTML page with a 200 (a server that is
   * not the referee), an empty body, broken JSON.
   */
  text(
    body: string,
    {
      status = 200,
      contentType = "text/plain",
    }: { status?: number; contentType?: string | null } = {},
  ): Answer {
    return { type: "response", status, body, contentType };
  },

  /**
   * No answer until the request is cancelled: the loading state, held open.
   * With fake timers, advancing the clock by `READ_TIMEOUT_MS` makes it a
   * timeout.
   */
  pending(): Answer {
    return held();
  },

  /** No answer until the test calls `release(answer)` on it. */
  held,
};

function sampleOfPeriod(period: string | null) {
  return (
    samples.UsageReport.find((sample) => sample.period === period) ??
    samples.UsageReport[0]
  );
}

/**
 * The running tournament of the samples once the operator stopped it: what
 * `POST /api/tournaments/{id}/stop` answers.
 */
export const stoppedByTheOperator = {
  ...samples.Tournament[0],
  status: "stopped",
  ended_at: "2026-12-07T15:07:30Z",
  stop_reason: "stopped by the operator",
} as const;

/**
 * A success for every endpoint, from the samples the Rust serializer wrote
 * (`src/types/generated/samples.ts`). `usage` answers with the sample of the
 * period asked for; the sample of `month` is the empty report.
 */
export function sampleAnswers(): Record<Endpoint, AnswerSpec> {
  return {
    models: answer.json(samples.ModelCatalogue[0]),
    createTournament: answer.json(samples.Tournament[0], 201),
    stopTournament: answer.json(stoppedByTheOperator),
    results: answer.json(samples.TournamentResults[0]),
    log: answer.json(samples.RoundLog[0]),
    usage: (request) =>
      answer.json(sampleOfPeriod(request.search.get("period"))),
  };
}

const ROUTES: readonly [Endpoint, string, RegExp][] = [
  ["models", "GET", new RegExp(`^${API_BASE}/models$`)],
  ["createTournament", "POST", new RegExp(`^${API_BASE}/tournaments$`)],
  [
    "stopTournament",
    "POST",
    new RegExp(`^${API_BASE}/tournaments/([^/]+)/stop$`),
  ],
  ["results", "GET", new RegExp(`^${API_BASE}/tournaments/([^/]+)/results$`)],
  ["log", "GET", new RegExp(`^${API_BASE}/rounds/([^/]+)/log$`)],
  ["usage", "GET", new RegExp(`^${API_BASE}/usage$`)],
];

function parseRequest(url: string, init: RequestInit): FakeRequest {
  const method = init.method ?? "GET";
  const [path = "", query = ""] = url.split("?", 2);
  let endpoint: Endpoint | null = null;
  let id: string | null = null;
  for (const [name, routeMethod, pattern] of ROUTES) {
    const match = pattern.exec(path);
    if (match && routeMethod === method) {
      endpoint = name;
      id = match[1] === undefined ? null : decodeURIComponent(match[1]);
      break;
    }
  }
  const body =
    typeof init.body === "string"
      ? (JSON.parse(init.body) as unknown)
      : undefined;
  return {
    endpoint,
    method,
    url,
    id,
    search: new URLSearchParams(query),
    body,
    signal: init.signal ?? null,
  };
}

export type FakeApi = {
  /** Give it to `createApiQueryClient`; `renderApp` and `apiWrapper` do. */
  readonly fetch: Fetch;
  /** Every request received, oldest first. */
  readonly requests: readonly FakeRequest[];
  /** The requests received by one endpoint, oldest first. */
  requestsTo(endpoint: Endpoint): FakeRequest[];
  /** Changes how an endpoint answers, for the requests still to come. */
  answer(endpoint: Endpoint, spec: AnswerSpec): void;
};

/**
 * A fake referee with the given answers. Endpoints left out answer
 * `404 not_found`; pass `sampleAnswers()` for a referee that knows
 * everything.
 */
export function fakeApi(
  answers: Partial<Record<Endpoint, AnswerSpec>> = {},
): FakeApi {
  const specs = new Map(Object.entries(answers)) as Map<Endpoint, AnswerSpec>;
  const requests: FakeRequest[] = [];

  /** How `request` is answered; `position` counts the earlier requests to its endpoint. */
  function pick(request: FakeRequest, position: number): Answer {
    const spec =
      request.endpoint === null ? undefined : specs.get(request.endpoint);
    const chosen =
      typeof spec === "function"
        ? spec(request)
        : Array.isArray(spec)
          ? (spec as readonly Answer[])[Math.min(position, spec.length - 1)]
          : (spec as Answer | undefined);
    return (
      chosen ??
      answer.refereeError("not_found", {
        message: `fakeApi: no answer for ${request.method} ${request.url}`,
      })
    );
  }

  async function respond(given: Answer, signal: AbortSignal | null) {
    let chosen = given;
    while (chosen.type === "held") {
      chosen = await chosen.wait(signal);
    }
    if (signal?.aborted) {
      throw abortError();
    }
    if (chosen.type === "network-error") {
      throw new TypeError("Failed to fetch");
    }
    const headers =
      chosen.contentType === null
        ? undefined
        : { "Content-Type": chosen.contentType };
    // A body is not allowed with these statuses.
    const body = [204, 205, 304].includes(chosen.status) ? null : chosen.body;
    return new Response(body, { status: chosen.status, headers });
  }

  const fetch: Fetch = async (url, init) => {
    const request = parseRequest(url, init);
    const position = requests.filter(
      (earlier) => earlier.endpoint === request.endpoint,
    ).length;
    requests.push(request);
    if (request.signal?.aborted) {
      throw abortError();
    }
    return respond(pick(request, position), request.signal);
  };

  return {
    fetch,
    requests,
    requestsTo: (endpoint) =>
      requests.filter((request) => request.endpoint === endpoint),
    answer(endpoint, spec) {
      specs.set(endpoint, spec);
    },
  };
}
