/**
 * What the screens read from the live store.
 *
 * Every selector returns either a primitive or an object the store already
 * holds, never one built on the fly: a component that reads through one of
 * them re-renders only when that value changes. The selectors of a round take
 * its id (`null` while there is none) and answer `null`, `0`, `""` or an
 * empty list for a round the store does not hold.
 */
import { timingOfPhases, timingText } from "../rules/timing.ts";
import type {
  Attack,
  Phase,
  RoundId,
  Score,
  Side,
  TournamentId,
} from "../types/index.ts";
import type {
  AgentLive,
  DiagnosisLive,
  LlmCall,
  PhaseEntry,
  RoundLive,
  SloPoint,
  StreamGap,
  ToolCallLive,
  UsageTotals,
} from "./state.ts";
import type { ConnectionState, ConnectionStatus, LiveState } from "./store.ts";

type Selector<T> = (state: LiveState) => T;

const NONE: readonly never[] = [];

function roundOf(state: LiveState, id: RoundId | null): RoundLive | undefined {
  return id === null ? undefined : state.rounds[id];
}

// The connection.

/** `connecting`, `open`, `reconnecting` or `closed`: the live badge. */
export const selectConnectionStatus: Selector<ConnectionStatus> = (state) =>
  state.connection.status;

/** The status with the failure count and the time of the next attempt. */
export const selectConnection: Selector<ConnectionState> = (state) =>
  state.connection;

/** Holes detected in the stream, oldest first. Empty when nothing was lost. */
export const selectGaps: Selector<readonly StreamGap[]> = (state) => state.gaps;

// Across rounds.

/** The round being played, or the last one played. */
export const selectCurrentRoundId: Selector<RoundId | null> = (state) =>
  state.roundOrder.at(-1) ?? null;

/** Ids of the rounds the store holds, oldest first. */
export const selectRoundIds: Selector<readonly RoundId[]> = (state) =>
  state.roundOrder;

/** Running total of the tournament: the big scores. */
export const selectTournamentScore: Selector<Score | null> = (state) =>
  state.tournament.score;

/** The latest model calls of both sides, oldest first. */
export const selectRecentCalls: Selector<readonly LlmCall[]> = (state) =>
  state.recentCalls;

// One round: header, clock and timeline.

/**
 * The whole round. Changes with every event of the round: prefer the
 * narrower selectors below in anything that renders often.
 */
export const selectRound =
  (id: RoundId | null): Selector<RoundLive | null> =>
  (state) =>
    roundOf(state, id) ?? null;

/** Position of the round in its tournament ("Round 07"). */
export const selectRoundNumber =
  (id: RoundId | null): Selector<number | null> =>
  (state) =>
    roundOf(state, id)?.number ?? null;

/** The tournament of the round, as its `round.opened` named it. */
export const selectRoundTournament =
  (id: RoundId | null): Selector<TournamentId | null> =>
  (state) =>
    roundOf(state, id)?.tournamentId ?? null;

export const selectPhase =
  (id: RoundId | null): Selector<Phase | null> =>
  (state) =>
    roundOf(state, id)?.phase ?? null;

/** The phases entered so far, each with its time: the timeline. */
export const selectPhases =
  (id: RoundId | null): Selector<readonly PhaseEntry[]> =>
  (state) =>
    roundOf(state, id)?.phases ?? NONE;

/** Start of the round clock. */
export const selectOpenedAt =
  (id: RoundId | null): Selector<string | null> =>
  (state) =>
    roundOf(state, id)?.openedAt ?? null;

/** End of the round clock. `null` while the round is played. */
export const selectFinishedAt =
  (id: RoundId | null): Selector<string | null> =>
  (state) =>
    roundOf(state, id)?.finishedAt ?? null;

/** Points of the round. */
export const selectRoundScore =
  (id: RoundId | null): Selector<Score | null> =>
  (state) =>
    roundOf(state, id)?.score ?? null;

export const selectWinner =
  (id: RoundId | null): Selector<Side | null> =>
  (state) =>
    roundOf(state, id)?.winner ?? null;

/** Whether part of the round was missed (joined late, or a gap). */
export const selectIsIncomplete =
  (id: RoundId | null): Selector<boolean> =>
  (state) =>
    roundOf(state, id)?.incomplete ?? false;

// One round: the two sides.

/**
 * Everything about one side. Changes with every text delta: prefer the
 * narrower selectors below in anything that does not show the text.
 */
export const selectAgent =
  (id: RoundId | null, side: Side): Selector<AgentLive | null> =>
  (state) =>
    roundOf(state, id)?.agents[side] ?? null;

/** The side's reasoning so far. */
export const selectAgentText =
  (id: RoundId | null, side: Side): Selector<string> =>
  (state) =>
    roundOf(state, id)?.agents[side].text ?? "";

export const selectAgentModel =
  (id: RoundId | null, side: Side): Selector<string | null> =>
  (state) =>
    roundOf(state, id)?.agents[side].model ?? null;

/** Token, cost and duration totals of the side in the round. */
export const selectAgentUsage =
  (id: RoundId | null, side: Side): Selector<UsageTotals | null> =>
  (state) =>
    roundOf(state, id)?.agents[side].usage ?? null;

/**
 * What the side's model calls of the round cost, in millionths of a US
 * dollar: the sum of the `cost_micro_usd` the agents estimated for the
 * `llm.usage` events of that round, a late report included. `0` until the
 * side's first call. A number, so a reader renders only when it changes.
 */
export const selectAgentCost =
  (id: RoundId | null, side: Side): Selector<number | null> =>
  (state) =>
    roundOf(state, id)?.agents[side].usage.costMicroUsd ?? null;

/**
 * What the side wrote since its latest tool call: the reason of its next
 * call, or its latest thought. Not sealed here: read Red's through the
 * secrecy rules of the screen.
 */
export const selectSinceCall =
  (id: RoundId | null, side: Side): Selector<string> =>
  (state) =>
    roundOf(state, id)?.agents[side].sinceCall ?? "";

/** The side's tool calls with their results, oldest first. */
export const selectToolCalls =
  (id: RoundId | null, side: Side): Selector<readonly ToolCallLive[]> =>
  (state) =>
    roundOf(state, id)?.agents[side].tools ?? NONE;

/** Number of the side's calls the referee allowed. */
export const selectAllowedToolCalls =
  (id: RoundId | null, side: Side): Selector<number> =>
  (state) =>
    roundOf(state, id)?.agents[side].toolCounts.allowed ?? 0;

/** Number of the side's calls the referee refused. */
export const selectRefusedToolCalls =
  (id: RoundId | null, side: Side): Selector<number> =>
  (state) =>
    roundOf(state, id)?.agents[side].toolCounts.refused ?? 0;

// One round: SLO series and markers.

/** The SLO series of the round, oldest first. */
export const selectSlo =
  (id: RoundId | null): Selector<readonly SloPoint[]> =>
  (state) =>
    roundOf(state, id)?.slo ?? NONE;

/** The latest reading: the traffic map and the per-service cards. */
export const selectLatestSlo =
  (id: RoundId | null): Selector<SloPoint | null> =>
  (state) =>
    roundOf(state, id)?.slo.at(-1) ?? null;

/** The diagnoses Blue declared, graded, oldest first. */
export const selectDiagnoses =
  (id: RoundId | null): Selector<readonly DiagnosisLive[]> =>
  (state) =>
    roundOf(state, id)?.diagnoses ?? NONE;

// One round: Red's attack.

/**
 * When Red's attack was applied: the attack marker. Known as soon as it
 * happens, unlike what the attack is.
 */
export const selectAttackedAt =
  (id: RoundId | null): Selector<string | null> =>
  (state) =>
    roundOf(state, id)?.attackedAt ?? null;

/**
 * Red's answer sheet, once the round is finished. `null` until then, even
 * though the stream delivers it when the attack is applied: this is the only
 * way the screens read it, so masking is what happens by default.
 */
export const selectRevealedAttack =
  (id: RoundId | null): Selector<Attack | null> =>
  (state) => {
    const round = roundOf(state, id);
    if (round === undefined || round.phase !== "finished") {
      return null;
    }
    return state.sealedAttacks[round.id] ?? null;
  };

/**
 * Red's time to attack and Blue's time on the round, in one plain line
 * (`rules/timing.ts`); empty before the attack.
 */
export const selectRoundTiming =
  (id: RoundId | null, limitMs: number | null): Selector<string> =>
  (state) => {
    const round = roundOf(state, id);
    if (round === undefined) {
      return "";
    }
    return timingText({
      ...timingOfPhases(round.openedAt, round.phases),
      limitMs,
      winner: round.winner,
    });
  };
