import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { usage } from "../live/fixtures.ts";
import { installFakeEventSource } from "../live/fakeEventSource.ts";
import { ingest, initialLiveState, liveStore } from "../live/store.ts";
import { apiWrapper } from "../test/renderApp.tsx";
import { samples } from "../types/generated/samples.ts";
import type { UsageReport } from "../types/index.ts";
import { answer, fakeApi } from "./fakeApi.ts";
import { useUsageWithLive } from "./useUsageWithLive.ts";

// The latest round of the sample report, reported up to `seq` 316.
const ROUND_3 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
const report = JSON.parse(
  JSON.stringify(samples.UsageReport[1]),
) as UsageReport;

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("useUsageWithLive", () => {
  it("adds the calls the stream reports after the report, and only those", async () => {
    const api = fakeApi({ usage: answer.json(report) });
    const { result } = renderHook(
      () => useUsageWithLive({ period: "tournament" }),
      apiWrapper(api),
    );
    await waitFor(() => expect(result.current.data).toEqual(report));

    // 1610 tokens each: one already counted by the report, two new ones.
    act(() =>
      ingest(liveStore, [
        usage(316, "blue", ROUND_3),
        usage(317, "blue", ROUND_3),
        usage(318, "red", ROUND_3),
      ]),
    );

    expect(result.current.data?.totals.total.total_tokens).toBe(
      report.totals.total.total_tokens + 2 * 1610,
    );
    expect(result.current.data?.last_seq).toBe(318);
    expect(result.current.isSuccess).toBe(true);
  });

  it("is the plain query while the stream has nothing to add", async () => {
    const api = fakeApi({ usage: answer.refereeError("tournament_not_found") });
    const { result } = renderHook(
      () => useUsageWithLive({ period: "tournament", tournamentId: "gone" }),
      apiWrapper(api),
    );

    await waitFor(() => expect(result.current.isError).toBe(true));

    expect(result.current.data).toBeUndefined();
    expect(result.current.error?.kind).toBe("not_found");
  });
});
