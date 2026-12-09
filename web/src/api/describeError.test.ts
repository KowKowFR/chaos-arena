import { describe, expect, it } from "vitest";
import { messages } from "../i18n/index.ts";
import { describeApiError } from "./describeError.ts";
import { ApiError, type ApiErrorInit, type ApiErrorKind } from "./error.ts";

function error(init: Partial<ApiErrorInit> & { kind: ApiErrorKind }): ApiError {
  return new ApiError({ method: "GET", path: "/api/models", ...init });
}

const KINDS: ApiErrorKind[] = [
  "unreachable",
  "timeout",
  "server",
  "not_found",
  "rejected",
  "invalid_response",
  "aborted",
];

describe("describeApiError, for a read", () => {
  it.each<
    [string, Partial<ApiErrorInit> & { kind: ApiErrorKind }, string, boolean]
  >([
    [
      "the referee is not running",
      { kind: "unreachable", status: 502 },
      "L'arbitre est injoignable",
      true,
    ],
    [
      "it takes too long",
      { kind: "timeout" },
      "L'arbitre n'a pas répondu à temps",
      true,
    ],
    [
      "it fails",
      { kind: "server", status: 500, code: "internal" },
      "L'arbitre a échoué",
      true,
    ],
    [
      "it is starting or stopping",
      { kind: "server", status: 503, code: "unavailable" },
      "L'arbitre est indisponible",
      true,
    ],
    [
      "the route does not exist",
      { kind: "not_found", status: 404, code: "not_found" },
      "Introuvable",
      false,
    ],
    [
      "the tournament does not exist",
      { kind: "not_found", status: 404, code: "tournament_not_found" },
      "Ce tournoi n'existe pas",
      false,
    ],
    [
      "the round does not exist",
      { kind: "not_found", status: 404, code: "round_not_found" },
      "Cette manche n'existe pas",
      false,
    ],
    [
      "the request is refused",
      { kind: "rejected", status: 400, code: "invalid_request" },
      "L'arbitre a refusé la requête",
      false,
    ],
    [
      "the code is unknown to this build",
      { kind: "rejected", status: 409, code: "tournament_paused" },
      "L'arbitre a refusé la requête",
      false,
    ],
    [
      "another server answered",
      { kind: "invalid_response", status: 200 },
      "Réponse inattendue",
      true,
    ],
  ])("says so when %s", (_, init, title, canRetry) => {
    const description = describeApiError(error(init));

    expect(description.title).toBe(title);
    expect(description.canRetry).toBe(canRetry);
  });

  it("has words for every kind of failure", () => {
    for (const kind of KINDS) {
      const { title, text } = describeApiError(error({ kind }));
      expect(title).toBe(messages.api.errors[kind].title);
      expect(text).not.toBe("");
    }
  });

  it("quotes the referee's words, and keeps the request line apart", () => {
    const description = describeApiError(
      error({
        kind: "rejected",
        method: "POST",
        path: "/api/tournaments",
        status: 422,
        code: "invalid_config",
        refereeMessage: "rounds must be between 1 and 20, got 40",
      }),
    );

    expect(description).toEqual({
      title: "La configuration a été refusée",
      text: "Elle enfreint une règle de l'arbitre, indiquée ci-dessous.",
      quote: "L'arbitre indique : rounds must be between 1 and 20, got 40",
      details: ["POST /api/tournaments · HTTP 422 · invalid_config"],
      canRetry: false,
    });
  });

  it("says what came back when the referee did not explain itself", () => {
    const description = describeApiError(
      error({
        kind: "unreachable",
        status: 502,
        detail: "no error body from the referee",
      }),
    );

    expect(description.quote).toBeNull();
    expect(description.details).toEqual([
      "GET /api/models · HTTP 502 · no error body from the referee",
    ]);
    expect(
      describeApiError(error({ kind: "unreachable", detail: "network error" }))
        .details,
    ).toEqual(["GET /api/models · network error"]);
  });
});

describe("describeApiError, for a write", () => {
  it.each<ApiErrorKind>(["unreachable", "timeout", "invalid_response"])(
    "says the request may have gone through after %s, and offers no retry",
    (kind) => {
      const description = describeApiError(error({ kind }), "write");

      expect(description.title).toBe("Pas de réponse de l'arbitre");
      expect(description.text).toMatch(/est peut-être passée/);
      expect(description.canRetry).toBe(false);
    },
  );

  it("names a refusal the same way as for a read", () => {
    const description = describeApiError(
      error({ kind: "rejected", status: 409, code: "tournament_running" }),
      "write",
    );

    expect(description.title).toBe("Un tournoi est déjà en cours");
    expect(description.canRetry).toBe(false);
  });

  it("says when the tournament to stop is not running", () => {
    const description = describeApiError(
      error({
        kind: "rejected",
        status: 409,
        code: "tournament_not_running",
        refereeMessage: "the tournament is finished",
      }),
      "write",
    );

    expect(description.title).toBe("Ce tournoi n'est pas en cours");
    expect(description.text).toBe(
      "Il a joué sa dernière manche : il n'y a plus rien à arrêter.",
    );
    expect(description.quote).toBe(
      "L'arbitre indique : the tournament is finished",
    );
    expect(description.canRetry).toBe(false);
  });
});
