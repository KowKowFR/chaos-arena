/*
 * Replay screen (design/DESIGN.md §6.6, design/reference/05-replay.dc.html).
 *
 * One finished round, step by step, from `GET /api/rounds/{id}/log`: the
 * player (previous, play and pause, next, one pill per step), the step on
 * screen with the reasoning of its agent and the call it sent to the
 * referee, the points after it and the analysis of the round.
 *
 * LINKS. `replayPath(roundId)` opens the first step. `?step=n` opens step n
 * (counted from 1, as the screen counts them), for a link to a precise
 * moment: `${replayPath(roundId)}?step=4`. The URL follows the step on
 * screen, so it can be copied at any time.
 *
 * WITHOUT A ROUND (`/replay`, the sidebar link). The read API has no list
 * of rounds, so the screen sends the reader to the results, where rounds
 * are listed.
 *
 * FILES. ReplayPage is the route; RoundReplay lays out a loaded log; the
 * player is Player with useReplayPlayer, over the pure functions of
 * player.ts. What a step shows comes from pure functions too: steps.ts
 * reads the log, title.ts, verdict.ts, statement.ts and panel.ts describe a
 * step, header.ts the round, scores.ts the bars and analysis.ts the
 * analysis.
 */
import { Link, useParams } from "react-router";
import { QueryView, useRoundLog } from "../../api/index.ts";
import { messages } from "../../i18n/index.ts";
import { paths, resultsPath, type ReplayParams } from "../../routing/paths.ts";
import { EmptyState } from "../../ui/EmptyState.tsx";
import { BackIcon } from "./icons.tsx";
import styles from "./ReplayPage.module.css";
import { RoundReplay } from "./RoundReplay.tsx";

const t = messages.replay;

/** What the screen shows without a round in the URL. */
function NoRound() {
  return (
    <EmptyState title={t.noRound.title} text={t.noRound.text}>
      <Link to={paths.results} className={styles.action}>
        {t.noRound.action}
      </Link>
    </EmptyState>
  );
}

/** Replay (design/DESIGN.md §6.6): one round, step by step. */
export function ReplayPage() {
  const { roundId } = useParams<ReplayParams>();
  const log = useRoundLog(roundId);
  const tournamentId: unknown = log.data?.summary?.round?.tournament_id;
  const loaded = log.data !== undefined;

  return (
    <div className={styles.page}>
      <div className={styles.content}>
        <Link
          to={
            typeof tournamentId === "string" && tournamentId !== ""
              ? resultsPath(tournamentId)
              : paths.results
          }
          className={`ca-up ${styles.back}`}
        >
          <BackIcon />
          {t.back}
        </Link>
        {/* Once the log is loaded, the title says how the round ended. */}
        {!loaded && (
          <h1 className={`ca-up ${styles.delay1} ${styles.title}`}>
            {t.title}
          </h1>
        )}
        <div
          className={
            loaded ? styles.round : `ca-up ${styles.delay2} ${styles.state}`
          }
        >
          <QueryView query={log} loadingLabel={t.loading} idle={<NoRound />}>
            {(data) => <RoundReplay key={roundId} log={data} />}
          </QueryView>
        </div>
      </div>
    </div>
  );
}
