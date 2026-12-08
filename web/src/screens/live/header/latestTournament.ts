import { useEffect, useRef } from "react";
import { useUsage } from "../../../api/index.ts";
import { useLive, type LiveState } from "../../../live/index.ts";
import type { Tournament, TournamentId } from "../../../types/index.ts";
import { SAMPLE_TOURNAMENT } from "../demo/sampleRound.ts";

/**
 * The tournament the stream is playing, or played last; `null` for the
 * sample round of `?demo=1`, which the referee knows nothing of.
 */
const selectStreamedTournament = (state: LiveState) =>
  state.tournament.id === SAMPLE_TOURNAMENT ? null : state.tournament.id;

/**
 * The latest tournament the referee created, with where it stands: the
 * `tournament` of `GET /api/usage?period=tournament`. The referee plays one
 * tournament at a time, so a running tournament is always the latest one.
 * `null` until the report arrives, when there is no tournament, and when
 * the report cannot be read.
 *
 * The report is refreshed every ten seconds while the tournament runs
 * (src/api/policy.ts), so a stop or an end is seen within that time, and at
 * once after the screen's own stop (`useStopTournament`). It is asked for
 * again when the stream names a tournament the report does not: one created
 * elsewhere, whose first round opened.
 */
export function useLatestTournament(): Tournament | null {
  const usage = useUsage({ period: "tournament" });
  const latest = usage.data?.tournament ?? null;
  const streamed = useLive(selectStreamedTournament);
  const { refetch } = usage;
  const asked = useRef<TournamentId | null>(null);

  const loaded = usage.data !== undefined;
  const latestId = latest?.id ?? null;
  useEffect(() => {
    // Before the first report, its own request is on the way.
    if (!loaded || streamed === null || streamed === latestId) {
      return;
    }
    // Once per tournament the stream names: the latest tournament may be
    // newer than the one the stream still shows.
    if (asked.current !== streamed) {
      asked.current = streamed;
      void refetch();
    }
  }, [loaded, streamed, latestId, refetch]);

  return latest;
}
