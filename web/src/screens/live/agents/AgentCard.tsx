import { useId } from "react";
import { useSearchParams } from "react-router";
import { messages } from "../../../i18n/index.ts";
import {
  selectAgent,
  selectAgentModel,
  selectAllowedToolCalls,
  selectAttackedAt,
  selectCurrentRoundId,
  selectPhase,
  selectRoundNumber,
  selectRoundTournament,
  selectToolCalls,
  selectWinner,
  useLive,
} from "../../../live/index.ts";
import {
  modelInRound,
  slotInRound,
  swapsInRound,
} from "../../../format/players.ts";
import type { RoundId, Side, Tournament } from "../../../types/index.ts";
import { Card } from "../../../ui/Card.tsx";
import { classNames } from "../../../ui/classNames.ts";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { ActivityTimeline } from "../activity/ActivityTimeline.tsx";
import { repairStarted } from "../header/phaseTimeline.ts";
import { SideScore } from "../scoreboard/SideScore.tsx";
import styles from "./AgentCard.module.css";
import { agentState, type AgentState } from "./agentState.ts";
import { AgentStats } from "./AgentStats.tsx";
import { useIsWriting } from "./writing.ts";

const t = messages.live.agents;

/**
 * Whether the screen plays its sample round (`/live?demo=1`, LivePage.tsx).
 * The round is then played in this browser: as in the header, the state of
 * the connection to the referee says nothing about it.
 */
function useSampleRound(): boolean {
  const [searchParams] = useSearchParams();
  return searchParams.get("demo") === "1";
}

interface SideProps {
  /** The round on screen; `null` while the stream has not named one. */
  roundId: RoundId | null;
  side: Side;
}

/** The mark of the side: two chevrons pointing at the other side. */
function SideIcon({ side }: { side: Side }) {
  return (
    <div className={classNames(styles.tile, styles[`${side}Tile`])}>
      <svg
        width="18"
        height="18"
        viewBox="0 0 64 64"
        fill="currentColor"
        aria-hidden="true"
      >
        {side === "red" ? (
          <>
            <path d="M12 18h7l8 14-8 14h-7l8-14z" />
            <path d="M30 18h7l8 14-8 14h-7l8-14z" opacity="0.5" />
          </>
        ) : (
          <>
            <path d="M52 18h-7l-8 14 8 14h7l-8-14z" />
            <path d="M34 18h-7l-8 14 8 14h7l-8-14z" opacity="0.5" />
          </>
        )}
      </svg>
    </div>
  );
}

function stateLabel(state: AgentState): string {
  const label = t.state[state.kind];
  return typeof label === "function" ? label(state.searches) : label;
}

/**
 * "Thinking…", "Investigating · 3 searches": what the side is doing
 * (`agentState.ts`). It renders when the state changes, not on every
 * piece of text or tool call.
 */
function StateLine({ roundId, side, sample }: SideProps & { sample: boolean }) {
  const connection = useLive();
  const phase = useLive(selectPhase(roundId));
  const winner = useLive(selectWinner(roundId));
  const attacked = useLive(
    (state) => selectAttackedAt(roundId)(state) !== null,
  );
  const started = useLive((state) => {
    const agent = selectAgent(roundId, side)(state);
    return (
      agent !== null &&
      (agent.text !== "" || agent.usage.calls > 0 || agent.tools.length > 0)
    );
  });
  const allowedCalls = useLive(selectAllowedToolCalls(roundId, side));
  const repair = useLive(
    (state) =>
      side === "blue" && repairStarted(selectToolCalls(roundId, side)(state)),
  );
  const writing = useIsWriting(side);

  const state = agentState({
    side,
    connection: sample ? "open" : connection,
    hasRound: roundId !== null,
    phase,
    winner,
    attacked,
    writing,
    started,
    allowedCalls,
    repairStarted: repair,
  });

  return (
    <p className={styles.state}>
      <span
        className={classNames(
          styles.dot,
          styles[state.tone === "side" ? side : state.tone],
          state.live && "ca-live",
        )}
        aria-hidden="true"
      />
      {stateLabel(state)}
    </p>
  );
}

interface ModelIdProps extends SideProps {
  /** The latest tournament, whose configuration names the players. */
  tournament: Tournament | null;
}

/**
 * The model of the side: the one of its latest call, as the stream names
 * it, or, before its first call, the one the tournament gives the side in
 * this round. In a tournament that alternates roles, the two models swap
 * sides every round, which the line says in the even rounds.
 */
function ModelId({ roundId, side, tournament }: ModelIdProps) {
  const streamed = useLive(selectAgentModel(roundId, side));
  const number = useLive(selectRoundNumber(roundId));
  const tournamentId = useLive(selectRoundTournament(roundId));
  const config =
    tournament !== null && tournamentId === tournament.id
      ? tournament.config
      : null;
  const planned =
    config !== null && number !== null
      ? modelInRound(config, number, side)
      : null;
  const model = streamed ?? planned;
  const swapped =
    config !== null && number !== null && swapsInRound(config, number);
  const slot =
    config !== null && number !== null
      ? slotInRound(config, number, side)
      : null;

  return (
    <p className={styles.model}>
      {slot !== null && (
        <span className={classNames(styles.slot, styles[`slot${slot}`])}>
          {t.model.slot(slot)}
        </span>
      )}
      <VisuallyHidden>
        {t.model.label}
        {messages.punctuation.colon}
      </VisuallyHidden>
      {model === null ? (
        <>
          <span aria-hidden="true">{t.empty}</span>
          <VisuallyHidden>{t.model.unknown}</VisuallyHidden>
        </>
      ) : (
        model
      )}
      {swapped && <span className={styles.swapped}> · {t.model.swapped}</span>}
    </p>
  );
}

/**
 * Card of one agent (design/DESIGN.md §6.4, item 2): its name and state, its
 * score and model, its activity timeline (every step with its command,
 * reason, verdict, result, points and cost; Red's, like its attack, masked
 * until the round is over) and its numbers.
 *
 * Each part subscribes to what it shows: a text delta renders the latest
 * thought of its side and nothing else, and nothing of the other card.
 */
export function AgentCard({
  side,
  tournament = null,
}: {
  side: Side;
  /** The latest tournament, which names the players of each round. */
  tournament?: Tournament | null;
}) {
  const titleId = useId();
  const roundId = useLive(selectCurrentRoundId);
  const sample = useSampleRound();

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <div className={styles.identity}>
          <SideIcon side={side} />
          <div className={styles.names}>
            <h2 id={titleId} className={styles.title}>
              {t.name[side]}{" "}
              <span className={styles.role}>· {t.role[side]}</span>
            </h2>
            <StateLine roundId={roundId} side={side} sample={sample} />
          </div>
        </div>
        <div className={styles.scoreboard}>
          <SideScore side={side} />
          <ModelId roundId={roundId} side={side} tournament={tournament} />
        </div>
      </div>
      <ActivityTimeline roundId={roundId} side={side} />
      <AgentStats roundId={roundId} side={side} />
    </Card>
  );
}
