import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import { answer, fakeApi, sampleAnswers, type Answer } from "./fakeApi.ts";

async function body(response: Response): Promise<unknown> {
  return JSON.parse(await response.text());
}

describe("fakeApi, routing", () => {
  it("recognizes each endpoint of the read API, with its id and query", async () => {
    const api = fakeApi(sampleAnswers());

    await api.fetch("/api/models", { method: "GET" });
    await api.fetch("/api/tournaments", {
      method: "POST",
      body: '{"rounds":5}',
    });
    await api.fetch("/api/tournaments/t%2F1/stop", { method: "POST" });
    await api.fetch("/api/tournaments/t%2F1/results", { method: "GET" });
    await api.fetch("/api/rounds/r1/log", { method: "GET" });
    await api.fetch("/api/usage?period=round&round_id=r1", { method: "GET" });

    expect(
      api.requests.map(({ endpoint, method, id, body }) => ({
        endpoint,
        method,
        id,
        body,
      })),
    ).toEqual([
      { endpoint: "models", method: "GET", id: null, body: undefined },
      {
        endpoint: "createTournament",
        method: "POST",
        id: null,
        body: { rounds: 5 },
      },
      {
        endpoint: "stopTournament",
        method: "POST",
        id: "t/1",
        body: undefined,
      },
      { endpoint: "results", method: "GET", id: "t/1", body: undefined },
      { endpoint: "log", method: "GET", id: "r1", body: undefined },
      { endpoint: "usage", method: "GET", id: null, body: undefined },
    ]);
    expect(api.requestsTo("usage")[0]?.search.get("round_id")).toBe("r1");
  });

  it("answers what it does not know with the referee's 404, naming the request", async () => {
    const api = fakeApi();

    const unanswered = await api.fetch("/api/models", { method: "GET" });
    const unknown = await api.fetch("/api/nope", { method: "GET" });
    const wrongMethod = await api.fetch("/api/models", { method: "POST" });

    expect(unanswered.status).toBe(404);
    expect(await body(unanswered)).toEqual({
      error: {
        code: "not_found",
        message: "fakeApi: no answer for GET /api/models",
      },
    });
    expect(unknown.status).toBe(404);
    expect(wrongMethod.status).toBe(404);
    expect(api.requests.map((request) => request.endpoint)).toEqual([
      "models",
      null,
      null,
    ]);
  });
});

describe("fakeApi, answers", () => {
  it("serves the samples of the Rust serializer, the usage report of the period asked", async () => {
    const api = fakeApi(sampleAnswers());

    const models = await api.fetch("/api/models", { method: "GET" });
    const created = await api.fetch("/api/tournaments", {
      method: "POST",
      body: "{}",
    });
    const month = await api.fetch("/api/usage?period=month", { method: "GET" });

    expect(await body(models)).toEqual(samples.ModelCatalogue[0]);
    expect(created.status).toBe(201);
    expect(await body(month)).toEqual(samples.UsageReport[2]);
  });

  it("gives the answers of a list in order, then repeats the last one", async () => {
    const api = fakeApi({
      models: [
        answer.unreachable(),
        answer.json({ n: 2 }),
        answer.json({ n: 3 }),
      ],
    });
    const statuses: number[] = [];
    for (let i = 0; i < 4; i += 1) {
      statuses.push((await api.fetch("/api/models", { method: "GET" })).status);
    }

    expect(statuses).toEqual([502, 200, 200, 200]);
  });

  it("asks a function for the answer to each request", async () => {
    const api = fakeApi({
      results: (request) =>
        request.id === "known"
          ? answer.json(samples.TournamentResults[0])
          : answer.refereeError("tournament_not_found"),
    });

    const known = await api.fetch("/api/tournaments/known/results", {
      method: "GET",
    });
    const unknown = await api.fetch("/api/tournaments/other/results", {
      method: "GET",
    });

    expect([known.status, unknown.status]).toEqual([200, 404]);
  });

  it("changes an answer during the test", async () => {
    const api = fakeApi({ models: answer.unreachable() });
    api.answer("models", answer.json(samples.ModelCatalogue[0]));

    expect((await api.fetch("/api/models", { method: "GET" })).status).toBe(
      200,
    );
  });

  it.each<[string, Answer, number, string | null]>([
    ["the dev proxy without a referee", answer.unreachable(), 502, ""],
    ["a gateway's page", answer.gatewayPage(), 502, null],
    ["a refusal", answer.refereeError("tournament_running"), 409, null],
    [
      "a code outside the contract",
      answer.refereeError("unavailable", { status: 503 }),
      503,
      null,
    ],
  ])("answers %s with its status", async (_, given, status, text) => {
    const response = await fakeApi({ models: given }).fetch("/api/models", {
      method: "GET",
    });

    expect(response.status).toBe(status);
    if (text !== null) {
      expect(await response.text()).toBe(text);
    }
  });

  it("refuses a code outside the contract without its status", () => {
    expect(() => answer.refereeError("unavailable")).toThrow(/give the status/);
  });

  it("fails like fetch when the network fails", async () => {
    const api = fakeApi({ models: answer.networkError() });

    await expect(api.fetch("/api/models", { method: "GET" })).rejects.toThrow(
      TypeError,
    );
  });
});

describe("fakeApi, answers that wait", () => {
  it("holds a request until the test releases it, then answers later ones at once", async () => {
    const gate = answer.held();
    const api = fakeApi({ models: gate });
    let settled = false;
    const first = api
      .fetch("/api/models", { method: "GET" })
      .then((response) => {
        settled = true;
        return response;
      });

    await Promise.resolve();
    expect(settled).toBe(false);

    gate.release(answer.json({ ok: true }));
    expect((await first).status).toBe(200);
    expect((await api.fetch("/api/models", { method: "GET" })).status).toBe(
      200,
    );
  });

  it("fails a held request with an AbortError when it is cancelled", async () => {
    const api = fakeApi({ models: answer.pending() });
    const controller = new AbortController();
    const pending = api.fetch("/api/models", {
      method: "GET",
      signal: controller.signal,
    });

    controller.abort();

    await expect(pending).rejects.toMatchObject({ name: "AbortError" });
    expect(api.requests[0]?.signal?.aborted).toBe(true);
  });
});
