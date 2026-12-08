import { afterEach, describe, expect, it, vi } from "vitest";
import { samples } from "../types/generated/samples.ts";
import { ApiError, kindOfStatus, type ApiErrorKind } from "./error.ts";
import { answer, fakeApi, type Answer } from "./fakeApi.ts";
import { READ_TIMEOUT_MS, apiRequest, type Fetch } from "./http.ts";
import { modelCatalogueShape, tournamentShape } from "./shapes.ts";

const catalogue = samples.ModelCatalogue[0];

/** `GET /api/models`, answered with `given`. */
function getModels(given: Answer, signal?: AbortSignal) {
  const api = fakeApi({ models: given });
  return apiRequest({
    method: "GET",
    path: "/api/models",
    expect: modelCatalogueShape,
    fetch: api.fetch,
    signal,
  });
}

/** The error `promise` rejects with. */
async function failure(promise: Promise<unknown>): Promise<ApiError> {
  const error = await promise.then(
    () => null,
    (reason: unknown) => reason,
  );
  expect(error).toBeInstanceOf(ApiError);
  return error as ApiError;
}

afterEach(() => {
  vi.useRealTimers();
});

describe("apiRequest, when the referee answers", () => {
  it("returns the body of a 200", async () => {
    await expect(getModels(answer.json(catalogue))).resolves.toEqual(catalogue);
  });

  it("returns the body of a 201, and sends the body as JSON", async () => {
    const send = vi.fn<Fetch>(async () =>
      Response.json(samples.Tournament[0], { status: 201 }),
    );

    const tournament = await apiRequest({
      method: "POST",
      path: "/api/tournaments",
      body: samples.TournamentConfig[0],
      expect: tournamentShape,
      fetch: send,
    });

    expect(tournament).toEqual(samples.Tournament[0]);
    const [url, init] = send.mock.calls[0]!;
    expect(url).toBe("/api/tournaments");
    expect(init.method).toBe("POST");
    expect(init.headers).toEqual({
      Accept: "application/json",
      "Content-Type": "application/json",
    });
    expect(JSON.parse(init.body as string)).toEqual(
      samples.TournamentConfig[0],
    );
  });

  it("asks for JSON and sends no body with a read", async () => {
    const send = vi.fn<Fetch>(async () => Response.json(catalogue));

    await apiRequest({
      method: "GET",
      path: "/api/models",
      expect: modelCatalogueShape,
      fetch: send,
    });

    const [, init] = send.mock.calls[0]!;
    expect(init.headers).toEqual({ Accept: "application/json" });
    expect(init.body).toBeUndefined();
  });
});

describe("apiRequest, when the request fails", () => {
  it.each<{
    situation: string;
    given: Answer;
    kind: ApiErrorKind;
    status: number | null;
    code: string | null;
    detail: string | null;
  }>([
    {
      situation: "the network fails",
      given: answer.networkError(),
      kind: "unreachable",
      status: null,
      code: null,
      detail: "network error",
    },
    {
      situation: "the dev proxy cannot reach the referee (502, empty body)",
      given: answer.unreachable(),
      kind: "unreachable",
      status: 502,
      code: null,
      detail: "no error body from the referee",
    },
    {
      situation: "a gateway answers with its HTML error page",
      given: answer.gatewayPage(504),
      kind: "unreachable",
      status: 504,
      code: null,
      detail: "no error body from the referee",
    },
    {
      situation: "the referee fails (500 internal)",
      given: answer.refereeError("internal"),
      kind: "server",
      status: 500,
      code: "internal",
      detail: null,
    },
    {
      situation:
        "the referee is unavailable (503, a code outside the contract)",
      given: answer.refereeError("unavailable", { status: 503 }),
      kind: "server",
      status: 503,
      code: "unavailable",
      detail: null,
    },
    {
      situation: "the tournament does not exist",
      given: answer.refereeError("tournament_not_found"),
      kind: "not_found",
      status: 404,
      code: "tournament_not_found",
      detail: null,
    },
    {
      situation: "no route matches (404 without the referee's body)",
      given: answer.text("Not Found", { status: 404 }),
      kind: "not_found",
      status: 404,
      code: null,
      detail: "no error body from the referee",
    },
    {
      situation: "the configuration breaks a rule (422)",
      given: answer.refereeError("invalid_config"),
      kind: "rejected",
      status: 422,
      code: "invalid_config",
      detail: null,
    },
    {
      situation: "a tournament is running (409)",
      given: answer.refereeError("tournament_running"),
      kind: "rejected",
      status: 409,
      code: "tournament_running",
      detail: null,
    },
    {
      situation: "the referee sends a code this build does not know",
      given: answer.refereeError("tournament_paused", { status: 409 }),
      kind: "rejected",
      status: 409,
      code: "tournament_paused",
      detail: null,
    },
    {
      situation: "a 400 comes without the referee's body",
      given: answer.text("<h1>Bad Request</h1>", {
        status: 400,
        contentType: "text/html",
      }),
      kind: "rejected",
      status: 400,
      code: null,
      detail: "no error body from the referee",
    },
    {
      situation: "a 200 is an HTML page (a server that is not the referee)",
      given: answer.text("<!doctype html><html></html>", {
        contentType: "text/html; charset=utf-8",
      }),
      kind: "invalid_response",
      status: 200,
      code: null,
      detail: "not JSON (text/html)",
    },
    {
      situation: "a 200 has an empty body",
      given: answer.text(""),
      kind: "invalid_response",
      status: 200,
      code: null,
      detail: "empty body",
    },
    {
      situation: "a 200 is truncated JSON",
      given: answer.text('{"models": [', { contentType: "application/json" }),
      kind: "invalid_response",
      status: 200,
      code: null,
      detail: "not JSON (application/json)",
    },
    {
      situation: "a 200 carries the referee's error body",
      given: answer.json({ error: { code: "internal", message: "boom" } }),
      kind: "invalid_response",
      status: 200,
      code: null,
      detail: "ModelCatalogue.models: expected array, got nothing",
    },
    {
      situation: "a 200 is another type of object",
      given: answer.json(samples.Tournament[0]),
      kind: "invalid_response",
      status: 200,
      code: null,
      detail: "ModelCatalogue.models: expected array, got nothing",
    },
    {
      situation: "a 200 is a list",
      given: answer.json([catalogue]),
      kind: "invalid_response",
      status: 200,
      code: null,
      detail: "expected ModelCatalogue (an object), got array",
    },
  ])(
    "rejects with $kind when $situation",
    async ({ given, kind, status, code, detail }) => {
      const error = await failure(getModels(given));

      expect(error.kind).toBe(kind);
      expect(error.status).toBe(status);
      expect(error.code).toBe(code);
      expect(error.detail).toBe(detail);
      expect(error.method).toBe("GET");
      expect(error.path).toBe("/api/models");
    },
  );

  it("keeps the referee's message, meant for people", async () => {
    const error = await failure(
      getModels(
        answer.refereeError("invalid_config", {
          message: "rounds must be between 1 and 20, got 40",
        }),
      ),
    );

    expect(error.refereeMessage).toBe(
      "rounds must be between 1 and 20, got 40",
    );
  });

  it("says what failed in its message, for the console", async () => {
    const error = await failure(getModels(answer.unreachable()));

    expect(error.message).toBe(
      "GET /api/models: the referee is not reachable, HTTP 502, no error body from the referee",
    );
    expect(error.name).toBe("ApiError");
  });

  it("keeps the failure of fetch as its cause", async () => {
    const error = await failure(getModels(answer.networkError()));

    expect(error.cause).toBeInstanceOf(TypeError);
  });
});

describe("apiRequest, when the request is cancelled", () => {
  it("does not send a request whose signal is already aborted", async () => {
    const send = vi.fn<Fetch>();
    const controller = new AbortController();
    controller.abort();

    const error = await failure(
      apiRequest({
        method: "GET",
        path: "/api/models",
        expect: modelCatalogueShape,
        fetch: send,
        signal: controller.signal,
      }),
    );

    expect(error.kind).toBe("aborted");
    expect(send).not.toHaveBeenCalled();
  });

  it("aborts the request in flight and rejects with aborted", async () => {
    const controller = new AbortController();
    const pending = getModels(answer.pending(), controller.signal);

    controller.abort();

    expect((await failure(pending)).kind).toBe("aborted");
  });
});

describe("apiRequest, when the referee takes too long", () => {
  it("gives up after the timeout when no answer comes", async () => {
    vi.useFakeTimers();
    const pending = failure(getModels(answer.pending()));

    await vi.advanceTimersByTimeAsync(READ_TIMEOUT_MS);
    const error = await pending;

    expect(error.kind).toBe("timeout");
    expect(error.detail).toBe(`no answer after ${READ_TIMEOUT_MS} ms`);
  });

  it("gives up when the headers come in time but the body never ends", async () => {
    vi.useFakeTimers();
    const send: Fetch = async (_url, init) =>
      new Response(
        new ReadableStream({
          start(controller) {
            // What a browser does to the body of an aborted request.
            init.signal?.addEventListener("abort", () =>
              controller.error(new DOMException("aborted", "AbortError")),
            );
          },
        }),
      );
    const pending = failure(
      apiRequest({
        method: "GET",
        path: "/api/models",
        expect: modelCatalogueShape,
        fetch: send,
        timeoutMs: 2_000,
      }),
    );

    await vi.advanceTimersByTimeAsync(2_000);

    expect((await pending).kind).toBe("timeout");
  });

  it("leaves no timer behind once answered", async () => {
    vi.useFakeTimers();

    await getModels(answer.json(catalogue));

    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("kindOfStatus", () => {
  it.each<[number, boolean, ApiErrorKind]>([
    [400, true, "rejected"],
    [404, false, "not_found"],
    [404, true, "not_found"],
    [405, true, "rejected"],
    [409, true, "rejected"],
    [422, true, "rejected"],
    [429, false, "rejected"],
    [500, true, "server"],
    [503, true, "server"],
    [500, false, "unreachable"],
    [502, false, "unreachable"],
    [504, false, "unreachable"],
    [302, false, "invalid_response"],
  ])(
    "classifies %i (referee's body: %s) as %s",
    (status, fromReferee, kind) => {
      expect(kindOfStatus(status, fromReferee)).toBe(kind);
    },
  );
});

describe("ApiError", () => {
  it.each<[ApiErrorKind, boolean]>([
    ["unreachable", true],
    ["timeout", true],
    ["server", true],
    ["not_found", false],
    ["rejected", false],
    ["invalid_response", false],
    ["aborted", false],
  ])("says whether %s is worth another attempt: %s", (kind, transient) => {
    const error = new ApiError({ kind, method: "GET", path: "/api/models" });

    expect(error.isTransient).toBe(transient);
  });
});
