import type { UseQueryResult } from "@tanstack/react-query";
import { useMemo } from "react";
import { useShallow } from "zustand/react/shallow";
import { selectRecentCalls, useLive, type LiveState } from "../live/index.ts";
import type { UsageReport } from "../types/index.ts";
import type { ApiError } from "./error.ts";
import { withLiveUsage, type RoundTournaments } from "./liveUsage.ts";
import type { UsageScope } from "./paths.ts";
import { useUsage } from "./queries.ts";

function selectRoundTournaments(state: LiveState): RoundTournaments {
  return Object.fromEntries(
    state.roundOrder.map((id) => [id, state.rounds[id]?.tournamentId ?? null]),
  );
}

/**
 * `useUsage`, with the model calls the live stream reported since the
 * report added to it: the counters of the Usage screen and of the usage
 * card of the Live screen move with every call instead of every refresh.
 *
 * It returns the same result as `useUsage`, whose `data` is the report
 * brought up to date (see `liveUsage.ts` for what is and what is not), so
 * it goes to `QueryView` like any other query.
 *
 * It opens the live stream, like any reader of `useLive`: in a test, install
 * the fake `EventSource` of `live/fakeEventSource.ts` first.
 */
export function useUsageWithLive(
  scope: UsageScope,
): UseQueryResult<UsageReport, ApiError> {
  const query = useUsage(scope);
  const calls = useLive(selectRecentCalls);
  const tournaments = useLive(useShallow(selectRoundTournaments));
  const report = query.data;
  const data = useMemo(
    () =>
      report === undefined
        ? undefined
        : withLiveUsage(report, calls, tournaments),
    [report, calls, tournaments],
  );
  return data === report
    ? query
    : ({ ...query, data } as UseQueryResult<UsageReport, ApiError>);
}
