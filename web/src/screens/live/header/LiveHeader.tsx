import { messages } from "../../../i18n/index.ts";
import {
  selectRoundTiming,
  selectCurrentRoundId,
  selectPhase,
  selectRoundNumber,
  useLive,
} from "../../../live/index.ts";
import type { RoundId, Tournament } from "../../../types/index.ts";
import { Badge } from "../../../ui/Badge.tsx";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import styles from "./LiveHeader.module.css";
import { liveStatus } from "./liveStatus.ts";
import { PhaseTimeline } from "./PhaseTimeline.tsx";
import { RoundClock } from "./RoundClock.tsx";
import { StopTournament } from "./StopTournament.tsx";

const t = messages.live;

interface RoundProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
}

/** The status badge and, when there is something to explain, a sentence. */
function StatusLine({
  roundId,
  sample,
  tournament,
}: RoundProps & { sample: boolean; tournament: Tournament | null }) {
  const connection = useLive();
  const phase = useLive(selectPhase(roundId));
  // The sample round is played in the browser: the state of the connection
  // to the referee says nothing about it.
  const status = liveStatus(
    sample ? "open" : connection,
    roundId !== null,
    phase,
    !sample && tournament?.status === "stopped",
  );
  let hint = t.status[status].hint;
  if (sample) {
    hint = t.sample.hint;
  } else if (status === "reconnecting" && roundId !== null) {
    hint = t.status.reconnecting.stale;
  } else if (status === "stopped" && tournament?.stop_reason) {
    hint = t.status.stopped.because(tournament.stop_reason);
  }

  return (
    <p className={styles.meta} role="status">
      <Badge
        tone={status === "live" ? "red" : "neutral"}
        className={styles.badge}
      >
        {status === "live" && (
          <span className={`ca-live ${styles.dot}`} aria-hidden="true" />
        )}
        {t.status[status].badge}
      </Badge>
      {sample && <Badge tone="amber">{t.sample.badge}</Badge>}
      {hint !== "" && <span>{hint}</span>}
    </p>
  );
}

/** "Round 07", or that there is none yet. */
function RoundTitle({ roundId }: RoundProps) {
  const number = useLive(selectRoundNumber(roundId));
  if (roundId === null) {
    return <p className={`${styles.round} ${styles.noRound}`}>{t.noRound}</p>;
  }
  return (
    <p className={`tabular-nums ${styles.round}`}>
      {t.round(number === null ? "--" : String(number).padStart(2, "0"))}
    </p>
  );
}

/** « Rouge a attaqué en 12 s · Bleu a réparé en 32 s · limite 10 min ». */
function RoundTimes({
  roundId,
  limitMs,
}: RoundProps & { limitMs: number | null }) {
  const text = useLive(selectRoundTiming(roundId, limitMs));
  return text === "" ? null : <p className={styles.times}>{text}</p>;
}

interface LiveHeaderProps {
  /** Whether the screen plays its sample round (`?demo=1`). */
  sample?: boolean;
  /**
   * The latest tournament, as the API says (`useLatestTournament`): the
   * control that stops it while it runs, and its stop in the status line.
   * `null` or left out while it is not known, and with the sample round.
   */
  tournament?: Tournament | null;
}

/**
 * Header of the Live screen (design/DESIGN.md §6.4, item 1): the live badge,
 * the round, the six-segment phase timeline and the round clock.
 *
 * Each part subscribes to what it shows and nothing else, so the reasoning
 * of the agents, the SLO samples and the scores can stream at full rate
 * without rendering anything here.
 *
 * Not shown, because neither the stream nor the API provides them yet: the
 * tournament and its matchup ("Tournament #04 · Red AI vs Blue AI"), the
 * number of rounds ("/ 20") and the round time limit ("of 10:00").
 *
 * Not in the design: the control that stops the running tournament, on a
 * row of its own under the header (`StopTournament.tsx`), and the status
 * line saying when the latest tournament was stopped, and why.
 */
export function LiveHeader({
  sample = false,
  tournament = null,
}: LiveHeaderProps) {
  const latest = sample ? null : tournament;
  const roundId = useLive(selectCurrentRoundId);

  return (
    <header className={`ca-up ${styles.header}`}>
      <div>
        {/* The screen name is the <h1>, as on every screen. The mockup has
            no room for it: the badge next to it already says "Live". */}
        <VisuallyHidden as="h1">{t.title}</VisuallyHidden>
        <StatusLine roundId={roundId} sample={sample} tournament={latest} />
        <RoundTitle roundId={roundId} />
        <RoundTimes
          roundId={roundId}
          limitMs={latest?.config.max_round_duration_ms ?? null}
        />
      </div>
      <div className={styles.timeline}>
        <PhaseTimeline roundId={roundId} />
      </div>
      <RoundClock roundId={roundId} />
      {latest !== null && <StopTournament tournament={latest} />}
    </header>
  );
}
