import { focusManager, type UseQueryResult } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { apiWrapper } from "../test/renderApp.tsx";
import { samples } from "../types/generated/samples.ts";
import type {
  RoundLog,
  TournamentConfig,
  TournamentResults,
  UsageReport,
} from "../types/index.ts";
import { ApiProvider } from "./ApiProvider.tsx";
import { createApiQueryClient } from "./client.ts";
import type { ApiError } from "./error.ts";
import {
  answer,
  fakeApi,
  stoppedByTheOperator,
  type Endpoint,
  type FakeApi,
} from "./fakeApi.ts";
import { apiKeys } from "./keys.ts";
import {
  CATALOGUE_STALE_MS,
  LIVE_POLL_MS,
  SETTLED_STALE_MS,
  USAGE_POLL_MS,
} from "./policy.ts";
import {
  useCreateTournament,
  useModels,
  useRoundLog,
  useStopTournament,
  useTournamentResults,
  useUsage,
} from "./queries.ts";
import { viewOf } from "./view.ts";

const TOURNAMENT = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
const ROUND = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

/** A sample, as a response arrives: parsed JSON of the declared type. */
function received<T>(sample: unknown): T {
  return JSON.parse(JSON.stringify(sample)) as T;
}

const catalogue = samples.ModelCatalogue[0];
const runningResults = received<TournamentResults>(
  samples.TournamentResults[0],
);
const finishedResults: TournamentResults = {
  ...runningResults,
  matchups: runningResults.matchups.map((matchup) => ({
    ...matchup,
    tournament: { ...matchup.tournament, status: "finished" },
  })),
};
const [finishedLog, playedLog] = samples.RoundLog.map((sample) =>
  received<RoundLog>(sample),
);
const [runningReport, , emptyReport] = samples.UsageReport.map((sample) =>
  received<UsageReport>(sample),
);

/**
 * The provider on a client with the real retry delays, for the tests that
 * run the clock themselves. `apiWrapper` does not wait between attempts.
 */
function realDelays(api: FakeApi) {
  const queryClient = createApiQueryClient({
    fetch: api.fetch,
    gcTime: Infinity,
  });
  function wrapper({ children }: { children: ReactNode }) {
    return <ApiProvider client={queryClient}>{children}</ApiProvider>;
  }
  return { queryClient, wrapper };
}

/** Lets the clock and the promises run for `ms`, and React render. */
async function advance(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
}

afterEach(() => {
  vi.useRealTimers();
  focusManager.setFocused(undefined);
});

describe("each hook, when the referee answers", () => {
  it("useModels returns the catalogue", async () => {
    const api = fakeApi({ models: answer.json(catalogue) });
    const { result } = renderHook(() => useModels(), apiWrapper(api));

    await waitFor(() => expect(result.current.isSuccess).toBe(true));

    expect(result.current.data).toEqual(catalogue);
    expect(api.requests.map((request) => request.url)).toEqual(["/api/models"]);
  });

  it("useTournamentResults asks for the results of its tournament", async () => {
    const api = fakeApi({ results: answer.json(finishedResults) });
    const { result } = renderHook(
      () => useTournamentResults(TOURNAMENT),
      apiWrapper(api),
    );

    await waitFor(() => expect(result.current.data).toEqual(finishedResults));
    expect(api.requests.map((request) => request.url)).toEqual([
      `/api/tournaments/${TOURNAMENT}/results`,
    ]);
  });

  it("useRoundLog asks for the log of its round", async () => {
    const api = fakeApi({ log: answer.json(finishedLog) });
    const { result } = renderHook(() => useRoundLog(ROUND), apiWrapper(api));

    await waitFor(() => expect(result.current.data).toEqual(finishedLog));
    expect(api.requests.map((request) => request.url)).toEqual([
      `/api/rounds/${ROUND}/log`,
    ]);
  });

  it("useUsage asks for the report of its scope", async () => {
    const api = fakeApi({ usage: answer.json(emptyReport) });
    const { result } = renderHook(
      () => useUsage({ period: "tournament", tournamentId: TOURNAMENT }),
      apiWrapper(api),
    );

    await waitFor(() => expect(result.current.data).toEqual(emptyReport));
    expect(api.requests.map((request) => request.url)).toEqual([
      `/api/usage?period=tournament&tournament_id=${TOURNAMENT}`,
    ]);
  });

  it("asks again for another id, and keeps each answer under its own key", async () => {
    const api = fakeApi({ log: answer.json(finishedLog) });
    const { result, rerender } = renderHook(
      ({ id }: { id: string }) => useRoundLog(id),
      { ...apiWrapper(api), initialProps: { id: ROUND } },
    );
    await waitFor(() => expect(result.current.isSuccess).toBe(true));

    rerender({ id: "another-round" });
    await waitFor(() => expect(api.requestsTo("log")).toHaveLength(2));

    expect(api.requestsTo("log").map((request) => request.id)).toEqual([
      ROUND,
      "another-round",
    ]);
  });
});

describe("each hook, without an id", () => {
  it.each([undefined, null, ""])(
    "requests nothing and stays idle for %j",
    async (id) => {
      const api = fakeApi();
      const { result } = renderHook(
        () => [useTournamentResults(id), useRoundLog(id)] as const,
        apiWrapper(api),
      );

      await act(() => Promise.resolve());

      const [results, log] = result.current;
      expect(api.requests).toEqual([]);
      expect(viewOf(results)).toEqual({ status: "idle" });
      expect(viewOf(log)).toEqual({ status: "idle" });
    },
  );
});

describe("each hook, when the request fails for good", () => {
  it.each<[string, Endpoint, () => UseQueryResult<unknown, ApiError>]>([
    ["useModels", "models", () => useModels()],
    ["useTournamentResults", "results", () => useTournamentResults(TOURNAMENT)],
    ["useRoundLog", "log", () => useRoundLog(ROUND)],
    ["useUsage", "usage", () => useUsage({ period: "month" })],
  ])(
    "%s reports a 404 at once, without retrying",
    async (_, endpoint, useHook) => {
      const api = fakeApi({ [endpoint]: answer.refereeError("not_found") });
      const { result } = renderHook(useHook, apiWrapper(api));

      await waitFor(() => expect(result.current.isError).toBe(true));

      expect(result.current.error?.kind).toBe("not_found");
      expect(api.requests).toHaveLength(1);
    },
  );

  it.each([
    [
      "a refused request (400)",
      answer.refereeError("invalid_request"),
      "rejected",
    ],
    ["an answer that is not a catalogue", answer.json([]), "invalid_response"],
  ] as const)("does not retry %s", async (_, given, kind) => {
    const api = fakeApi({ models: given });
    const { result } = renderHook(() => useModels(), apiWrapper(api));

    await waitFor(() => expect(result.current.isError).toBe(true));

    expect(result.current.error?.kind).toBe(kind);
    expect(api.requests).toHaveLength(1);
  });
});

describe("the retry policy, on the clock", () => {
  it("tries an unreachable referee three times in three seconds, then reports it", async () => {
    vi.useFakeTimers();
    const api = fakeApi({ models: answer.unreachable() });
    const { result } = renderHook(() => useModels(), realDelays(api));

    await advance(0);
    expect(api.requests).toHaveLength(1);
    expect(viewOf(result.current)).toEqual({
      status: "loading",
      retrying: true,
    });

    await advance(999);
    expect(api.requests).toHaveLength(1);
    await advance(1);
    expect(api.requests).toHaveLength(2);

    await advance(2_000);
    expect(api.requests).toHaveLength(3);
    expect(viewOf(result.current)).toMatchObject({
      status: "error",
      error: { kind: "unreachable" },
    });

    await advance(60_000);
    expect(api.requests).toHaveLength(3);
  });

  it("retries the referee's own failure once, after a second", async () => {
    vi.useFakeTimers();
    const api = fakeApi({ models: answer.refereeError("internal") });
    const { result } = renderHook(() => useModels(), realDelays(api));

    await advance(1_000);
    expect(api.requests).toHaveLength(2);
    expect(result.current.error?.kind).toBe("server");

    await advance(60_000);
    expect(api.requests).toHaveLength(2);
  });

  it("recovers when the referee comes back during the retries", async () => {
    vi.useFakeTimers();
    const api = fakeApi({
      models: [answer.unreachable(), answer.json(catalogue)],
    });
    const { result } = renderHook(() => useModels(), realDelays(api));

    await advance(1_000);

    expect(result.current.data).toEqual(catalogue);
    expect(result.current.error).toBeNull();
  });

  it("gives up on a request that gets no answer, then tries again", async () => {
    vi.useFakeTimers();
    const api = fakeApi({ models: answer.pending() });
    const { result } = renderHook(() => useModels(), realDelays(api));

    // 10 s of timeout, 1 s, 10 s, 2 s, 10 s.
    await advance(33_000);

    expect(api.requests).toHaveLength(3);
    expect(result.current.error?.kind).toBe("timeout");
  });
});

describe("cancellation", () => {
  it("aborts the request in flight when the last reader unmounts", async () => {
    const api = fakeApi({ models: answer.pending() });
    const { unmount } = renderHook(() => useModels(), apiWrapper(api));
    await waitFor(() => expect(api.requests).toHaveLength(1));
    const [request] = api.requests;

    unmount();

    expect(request?.signal?.aborted).toBe(true);
  });

  it("keeps the request while another reader still needs it", async () => {
    const api = fakeApi({ models: answer.pending() });
    const { wrapper } = apiWrapper(api);
    const first = renderHook(() => useModels(), { wrapper });
    renderHook(() => useModels(), { wrapper });
    await waitFor(() => expect(api.requests).toHaveLength(1));

    first.unmount();

    expect(api.requests[0]?.signal?.aborted).toBe(false);
  });
});

describe("freshness", () => {
  it("serves the catalogue from the cache for five minutes", async () => {
    vi.useFakeTimers();
    const api = fakeApi({ models: answer.json(catalogue) });
    const { wrapper } = realDelays(api);
    const first = renderHook(() => useModels(), { wrapper });
    await advance(0);
    first.unmount();

    await advance(CATALOGUE_STALE_MS - 1);
    renderHook(() => useModels(), { wrapper }).unmount();
    expect(api.requests).toHaveLength(1);

    await advance(1);
    renderHook(() => useModels(), { wrapper });
    await advance(0);
    expect(api.requests).toHaveLength(2);
  });

  it("polls the results while a matchup runs, and stops once all are over", async () => {
    vi.useFakeTimers();
    const api = fakeApi({
      results: [answer.json(runningResults), answer.json(finishedResults)],
    });
    renderHook(() => useTournamentResults(TOURNAMENT), realDelays(api));

    await advance(0);
    expect(api.requests).toHaveLength(1);
    await advance(LIVE_POLL_MS);
    expect(api.requests).toHaveLength(2);

    await advance(SETTLED_STALE_MS);
    expect(api.requests).toHaveLength(2);
  });

  it("polls the log of a round in play, not the log of a finished round", async () => {
    vi.useFakeTimers();
    const played = fakeApi({ log: answer.json(playedLog) });
    const finished = fakeApi({ log: answer.json(finishedLog) });
    renderHook(() => useRoundLog(ROUND), realDelays(played));
    renderHook(() => useRoundLog(ROUND), realDelays(finished));

    await advance(LIVE_POLL_MS * 3);

    expect(played.requests).toHaveLength(4);
    expect(finished.requests).toHaveLength(1);
  });

  it("polls a usage report every ten seconds while its tournament runs", async () => {
    vi.useFakeTimers();
    const moving = fakeApi({ usage: answer.json(runningReport) });
    const still = fakeApi({ usage: answer.json(emptyReport) });
    renderHook(() => useUsage({ period: "round" }), realDelays(moving));
    renderHook(() => useUsage({ period: "month" }), realDelays(still));

    await advance(USAGE_POLL_MS * 2);

    expect(moving.requests).toHaveLength(3);
    expect(still.requests).toHaveLength(1);
  });

  it("refreshes on focus what may have changed, not what is fresh", async () => {
    const api = fakeApi({
      models: answer.json(catalogue),
      results: answer.json(runningResults),
    });
    const { wrapper } = apiWrapper(api);
    renderHook(() => useModels(), { wrapper });
    renderHook(() => useTournamentResults(TOURNAMENT), { wrapper });
    await waitFor(() => expect(api.requests).toHaveLength(2));

    act(() => {
      focusManager.setFocused(false);
      focusManager.setFocused(true);
    });

    await waitFor(() => expect(api.requestsTo("results")).toHaveLength(2));
    expect(api.requestsTo("models")).toHaveLength(1);
  });
});

describe("useCreateTournament", () => {
  const config = received<TournamentConfig>(samples.TournamentConfig[0]);

  it("posts the configuration and returns the tournament", async () => {
    const api = fakeApi({
      createTournament: answer.json(samples.Tournament[0], 201),
    });
    const { result } = renderHook(() => useCreateTournament(), apiWrapper(api));

    const tournament = await act(() => result.current.mutateAsync(config));

    expect(tournament).toEqual(samples.Tournament[0]);
    expect(api.requests).toEqual([
      expect.objectContaining({
        endpoint: "createTournament",
        method: "POST",
        body: config,
      }),
    ]);
  });

  it("never sends a creation twice, even when no answer came back", async () => {
    const api = fakeApi({ createTournament: answer.unreachable() });
    const { result } = renderHook(() => useCreateTournament(), apiWrapper(api));

    act(() => result.current.mutate(config));

    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.error?.kind).toBe("unreachable");
    expect(api.requests).toHaveLength(1);
  });

  it("reports a refusal with its code and the referee's words", async () => {
    const api = fakeApi({
      createTournament: answer.refereeError("tournament_running", {
        message: "a tournament is running",
      }),
    });
    const { result } = renderHook(() => useCreateTournament(), apiWrapper(api));

    act(() => result.current.mutate(config));

    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.error).toMatchObject({
      kind: "rejected",
      code: "tournament_running",
      refereeMessage: "a tournament is running",
    });
  });

  it("marks the results and the usage reports stale once created", async () => {
    const api = fakeApi({
      createTournament: answer.json(samples.Tournament[0], 201),
      results: answer.json(finishedResults),
      usage: answer.json(emptyReport),
      models: answer.json(catalogue),
    });
    const { wrapper } = apiWrapper(api);
    renderHook(() => useTournamentResults(TOURNAMENT), { wrapper });
    renderHook(() => useUsage({ period: "month" }), { wrapper });
    renderHook(() => useModels(), { wrapper });
    const { result } = renderHook(() => useCreateTournament(), { wrapper });
    await waitFor(() => expect(api.requests).toHaveLength(3));

    await act(() => result.current.mutateAsync(config));

    await waitFor(() => expect(api.requestsTo("results")).toHaveLength(2));
    await waitFor(() => expect(api.requestsTo("usage")).toHaveLength(2));
    expect(api.requestsTo("models")).toHaveLength(1);
  });
});

describe("useStopTournament", () => {
  it("posts the stop of the tournament, without a body, and returns it stopped", async () => {
    const api = fakeApi({
      stopTournament: answer.json(stoppedByTheOperator),
    });
    const { result } = renderHook(() => useStopTournament(), apiWrapper(api));

    const tournament = await act(() => result.current.mutateAsync(TOURNAMENT));

    expect(tournament).toEqual(stoppedByTheOperator);
    expect(api.requests).toEqual([
      expect.objectContaining({
        endpoint: "stopTournament",
        method: "POST",
        id: TOURNAMENT,
        body: undefined,
        url: `/api/tournaments/${TOURNAMENT}/stop`,
      }),
    ]);
  });

  it("never sends a stop twice by itself, even when no answer came back", async () => {
    const api = fakeApi({ stopTournament: answer.unreachable() });
    const { result } = renderHook(() => useStopTournament(), apiWrapper(api));

    act(() => result.current.mutate(TOURNAMENT));

    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.error?.kind).toBe("unreachable");
    expect(api.requests).toHaveLength(1);
  });

  it("reports a tournament that is not running with its code and the referee's words", async () => {
    const api = fakeApi({
      stopTournament: answer.refereeError("tournament_not_running", {
        message: "the tournament is finished",
      }),
    });
    const { result } = renderHook(() => useStopTournament(), apiWrapper(api));

    act(() => result.current.mutate(TOURNAMENT));

    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.error).toMatchObject({
      kind: "rejected",
      status: 409,
      code: "tournament_not_running",
      refereeMessage: "the tournament is finished",
    });
  });

  it("shows the stopped tournament at once in the cached reports and results, then refreshes them", async () => {
    const refreshed = answer.held();
    const api = fakeApi({
      stopTournament: answer.json(stoppedByTheOperator),
      results: [answer.json(runningResults), refreshed],
      usage: [answer.json(runningReport), refreshed],
      log: answer.json(playedLog),
    });
    const { queryClient, wrapper } = apiWrapper(api);
    renderHook(() => useTournamentResults(TOURNAMENT), { wrapper });
    renderHook(() => useUsage({ period: "tournament" }), { wrapper });
    renderHook(() => useRoundLog(ROUND), { wrapper });
    const { result } = renderHook(() => useStopTournament(), { wrapper });
    await waitFor(() => expect(api.requests).toHaveLength(3));

    await act(() => result.current.mutateAsync(TOURNAMENT));

    const report = queryClient.getQueryData<UsageReport>(
      apiKeys.usage({ period: "tournament" }),
    );
    expect(report?.tournament).toEqual(stoppedByTheOperator);
    const results = queryClient.getQueryData<TournamentResults>(
      apiKeys.results(TOURNAMENT),
    );
    const matchupOf = (data: TournamentResults | undefined, id: string) =>
      data?.matchups.find((matchup) => matchup.tournament.id === id);
    expect(matchupOf(results, TOURNAMENT)?.tournament).toEqual(
      stoppedByTheOperator,
    );
    // The other matchups of the series are left as they were.
    const others = (data: TournamentResults | undefined) =>
      data?.matchups.filter((matchup) => matchup.tournament.id !== TOURNAMENT);
    expect(others(results)).not.toHaveLength(0);
    expect(others(results)).toEqual(others(runningResults));
    await waitFor(() => expect(api.requestsTo("results")).toHaveLength(2));
    await waitFor(() => expect(api.requestsTo("usage")).toHaveLength(2));
    await waitFor(() => expect(api.requestsTo("log")).toHaveLength(2));
  });

  it("leaves the reports of another tournament as they were", async () => {
    const other = { ...stoppedByTheOperator, id: "another-tournament" };
    const api = fakeApi({
      stopTournament: answer.json(other),
      usage: answer.json(runningReport),
    });
    const { queryClient, wrapper } = apiWrapper(api);
    renderHook(() => useUsage({ period: "tournament" }), { wrapper });
    const { result } = renderHook(() => useStopTournament(), { wrapper });
    await waitFor(() => expect(api.requestsTo("usage")).toHaveLength(1));

    await act(() => result.current.mutateAsync("another-tournament"));

    expect(
      queryClient.getQueryData<UsageReport>(
        apiKeys.usage({ period: "tournament" }),
      )?.tournament,
    ).toEqual(runningReport.tournament);
  });
});

describe("viewOf", () => {
  it("is loading while the first answer is awaited", async () => {
    const api = fakeApi({ models: answer.pending() });
    const { result } = renderHook(() => useModels(), apiWrapper(api));

    expect(viewOf(result.current)).toEqual({
      status: "loading",
      retrying: false,
    });
  });

  it("keeps the data when a refresh fails, with the error next to it", async () => {
    const api = fakeApi({
      models: [answer.json(catalogue), answer.unreachable()],
    });
    const { result } = renderHook(() => useModels(), apiWrapper(api));
    await waitFor(() => expect(result.current.isSuccess).toBe(true));

    await act(() => result.current.refetch());

    await waitFor(() =>
      expect(viewOf(result.current)).toMatchObject({
        status: "ready",
        data: catalogue,
        refreshError: { kind: "unreachable" },
        refreshing: false,
        updatedAt: result.current.dataUpdatedAt,
      }),
    );
    expect(api.requests).toHaveLength(4);
  });
});
