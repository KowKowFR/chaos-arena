/**
 * What the live stream has said so far, one state per round, and the pure
 * function that folds events into it.
 *
 * Every update returns new objects only along the path it changes: a part of
 * the state that an event does not touch keeps its identity, which is what
 * lets a component re-render only for what it reads.
 *
 * # Retention
 *
 * A tournament runs for hours, so nothing here grows without bound:
 *
 * - the {@link MAX_ROUNDS} most recent rounds are kept, older ones are dropped
 *   whole (their history belongs to the REST API);
 * - per round and side, the reasoning keeps its last {@link MAX_TEXT_CHARS}
 *   characters and the tool calls their last {@link MAX_TOOL_CALLS};
 * - per round, the SLO series keeps its last {@link MAX_SLO_POINTS} points
 *   (30 minutes at one sample every 2 s);
 * - across rounds, the last {@link MAX_RECENT_CALLS} model calls and the last
 *   {@link MAX_GAPS} gaps;
 * - the reason kept with a tool call, and the text written since the last
 *   call, keep their last {@link MAX_REASON_CHARS} characters.
 *
 * Counters and totals are exact whatever was trimmed.
 */
import type {
  Attack,
  GradedDiagnosis,
  LlmUsage,
  Phase,
  RoundId,
  Score,
  Side,
  SloSample,
  ToolCall,
  ToolCallId,
  ToolResult,
  TournamentId,
} from "../types/index.ts";
import { LIVE_EVENT_TYPES, type LiveEvent } from "./contract.ts";

export const MAX_ROUNDS = 5;
export const MAX_TEXT_CHARS = 200_000;
export const MAX_TOOL_CALLS = 500;
export const MAX_SLO_POINTS = 900;
export const MAX_RECENT_CALLS = 50;
export const MAX_GAPS = 20;
export const MAX_REASON_CHARS = 1_200;

/** Sums of the `llm.usage` events of one side in one round. */
export type UsageTotals = {
  /** Number of model calls. */
  calls: number;
  inputTokens: number;
  outputTokens: number;
  cacheCreationInputTokens: number;
  cacheReadInputTokens: number;
  /** Time spent waiting for the model. */
  durationMs: number;
  costMicroUsd: number;
};

/** A tool call and, once it returned, its result. */
export type ToolCallLive = {
  /** `seq` of the `tool.call` event: a stable key, in call order. */
  seq: number;
  /** When the referee ruled on the call. */
  at: string;
  call: ToolCall;
  /** `null` while an allowed call runs, and forever for a refused one. */
  result: ToolResult | null;
  resultAt: string | null;
  /**
   * What the side wrote between its previous call and this one: the reason
   * it gave for the call. `""` for a call made in the same turn as the
   * previous one. Its last {@link MAX_REASON_CHARS} characters.
   */
  reason: string;
  /**
   * What the side's model calls reported since its previous tool call cost,
   * in millionths of a US dollar: the thinking that led to this call. Usage
   * is reported in the background, so a report can land one call late.
   */
  spentMicroUsd: number;
  /**
   * How the points of the round changed right after this call, before any
   * other SLO reading: the referee scores the round after every call.
   * `null` when the score did not move.
   */
  scoreDelta: Score | null;
};

/** One side of a round. */
export type AgentLive = {
  /** The reasoning: every `agent.text` delta of the side, concatenated. */
  text: string;
  /** Model of the side's latest call. `null` before the first `llm.usage`. */
  model: string | null;
  usage: UsageTotals;
  /** The side's tool calls, oldest first. */
  tools: readonly ToolCallLive[];
  /** How many calls the referee allowed and refused. */
  toolCounts: { allowed: number; refused: number };
  /**
   * What the side wrote since its latest tool call: the reason of the next
   * call, or its latest thought. Its last {@link MAX_REASON_CHARS} characters.
   */
  sinceCall: string;
  /** `usage.costMicroUsd` when the side's latest tool call was received. */
  costAtCall: number;
};

/** The round entered `phase` at `at`. */
export type PhaseEntry = { phase: Phase; at: string };

/** One reading of the SLO series. */
export type SloPoint = {
  seq: number;
  at: string;
  /** `at` in milliseconds since the epoch, for a time axis. */
  t: number;
  sample: SloSample;
};

/** A diagnosis Blue declared, as the referee graded it. */
export type DiagnosisLive = {
  seq: number;
  at: string;
  callId: ToolCallId;
  graded: GradedDiagnosis;
};

/**
 * One round as the stream described it.
 *
 * Red's attack is not here: see {@link LiveData.sealedAttacks}.
 */
export type RoundLive = {
  id: RoundId;
  /** `null` until a `round.opened` or `round.finished` names it. */
  tournamentId: TournamentId | null;
  /** Position in the tournament, starting at 1. */
  number: number | null;
  /** Start of the round clock. */
  openedAt: string | null;
  finishedAt: string | null;
  winner: Side | null;
  /** Current phase. `null` when the stream was joined between two changes. */
  phase: Phase | null;
  /** The phases entered so far, in order, each with its time. */
  phases: readonly PhaseEntry[];
  /** Points of the round. */
  score: Score | null;
  /** When Red's attack was applied. Public, unlike the attack itself. */
  attackedAt: string | null;
  agents: Record<Side, AgentLive>;
  slo: readonly SloPoint[];
  diagnoses: readonly DiagnosisLive[];
  /**
   * The tool call a score change is put down to: the latest call or result
   * of the round, until an SLO reading comes, after which the referee
   * scores the round for the time that passed.
   */
  scoring: { side: Side; callId: ToolCallId } | null;
  /**
   * `true` when part of the round was not received: the stream was joined
   * after its `round.opened`, or a gap happened while it was played. Text,
   * tool calls and totals may then miss something.
   */
  incomplete: boolean;
};

/** A hole in the stream: no event between `afterSeq` and `beforeSeq`. */
export type StreamGap = {
  afterSeq: number;
  beforeSeq: number;
  /** Time of the event that revealed the gap. */
  at: string;
};

/** One model call, as reported by `llm.usage`. */
export type LlmCall = { seq: number; at: string; usage: LlmUsage };

export type TournamentLive = {
  id: TournamentId | null;
  /** Running total of the tournament, from the latest `score.updated`. */
  score: Score | null;
};

export type LiveData = {
  /** `seq` of the last event applied. The next connection resumes after it. */
  lastSeq: number | null;
  /** Latest `at` seen, in milliseconds since the epoch. */
  newestAt: number | null;
  rounds: Readonly<Record<RoundId, RoundLive>>;
  /** Ids of the rounds kept, oldest first. The last one is the current round. */
  roundOrder: readonly RoundId[];
  /**
   * Red's answer sheets, apart from the rounds so that nothing shows one by
   * accident. Read them through `selectRevealedAttack`, which answers only
   * once the round is finished.
   */
  sealedAttacks: Readonly<Record<RoundId, Attack>>;
  tournament: TournamentLive;
  /** The latest model calls of both sides, oldest first. */
  recentCalls: readonly LlmCall[];
  /** The latest gaps, oldest first. */
  gaps: readonly StreamGap[];
  /** Events dropped because their `seq` had already been applied. */
  duplicates: number;
  /** Times the stream restarted from another history. */
  restarts: number;
};

const NO_USAGE: UsageTotals = {
  calls: 0,
  inputTokens: 0,
  outputTokens: 0,
  cacheCreationInputTokens: 0,
  cacheReadInputTokens: 0,
  durationMs: 0,
  costMicroUsd: 0,
};

const NO_AGENT: AgentLive = {
  text: "",
  model: null,
  usage: NO_USAGE,
  tools: [],
  toolCounts: { allowed: 0, refused: 0 },
  sinceCall: "",
  costAtCall: 0,
};

export function emptyLiveData(): LiveData {
  return {
    lastSeq: null,
    newestAt: null,
    rounds: {},
    roundOrder: [],
    sealedAttacks: {},
    tournament: { id: null, score: null },
    recentCalls: [],
    gaps: [],
    duplicates: 0,
    restarts: 0,
  };
}

function emptyRound(id: RoundId, incomplete: boolean): RoundLive {
  return {
    id,
    tournamentId: null,
    number: null,
    openedAt: null,
    finishedAt: null,
    winner: null,
    phase: null,
    phases: [],
    score: null,
    attackedAt: null,
    agents: { red: NO_AGENT, blue: NO_AGENT },
    slo: [],
    diagnoses: [],
    scoring: null,
    incomplete,
  };
}

/** `items` with `item` at the end, without its oldest entries beyond `max`. */
function appendCapped<T>(items: readonly T[], item: T, max: number): T[] {
  const start = Math.max(0, items.length + 1 - max);
  return [...items.slice(start), item];
}

function enterPhase(round: RoundLive, phase: Phase, at: string): RoundLive {
  if (round.phases.at(-1)?.phase === phase) {
    return round.phase === phase ? round : { ...round, phase };
  }
  return { ...round, phase, phases: [...round.phases, { phase, at }] };
}

function withAgent(
  round: RoundLive,
  side: Side,
  change: (agent: AgentLive) => AgentLive,
): RoundLive {
  return {
    ...round,
    agents: { ...round.agents, [side]: change(round.agents[side]) },
  };
}

function appendText(text: string, delta: string): string {
  const next = text + delta;
  // Trimming to half the limit, not to the limit, keeps this from copying the
  // whole text on every delta once the limit is reached.
  return next.length > MAX_TEXT_CHARS ? next.slice(-MAX_TEXT_CHARS / 2) : next;
}

/** The end of `text`, at most {@link MAX_REASON_CHARS} characters. */
function tail(text: string): string {
  return text.length > MAX_REASON_CHARS ? text.slice(-MAX_REASON_CHARS) : text;
}

function addUsage(totals: UsageTotals, usage: LlmUsage): UsageTotals {
  return {
    calls: totals.calls + 1,
    inputTokens: totals.inputTokens + usage.input_tokens,
    outputTokens: totals.outputTokens + usage.output_tokens,
    cacheCreationInputTokens:
      totals.cacheCreationInputTokens + usage.cache_creation_input_tokens,
    cacheReadInputTokens:
      totals.cacheReadInputTokens + usage.cache_read_input_tokens,
    durationMs: totals.durationMs + usage.duration_ms,
    costMicroUsd: totals.costMicroUsd + usage.cost_micro_usd,
  };
}

function addToolCall(round: RoundLive, event: LiveEvent, call: ToolCall) {
  const scored = withAgent(round, call.side, (agent) => {
    const entry: ToolCallLive = {
      seq: event.seq,
      at: event.at,
      call,
      result: null,
      resultAt: null,
      reason: agent.sinceCall.trim(),
      spentMicroUsd: agent.usage.costMicroUsd - agent.costAtCall,
      scoreDelta: null,
    };
    return {
      ...agent,
      tools: appendCapped(agent.tools, entry, MAX_TOOL_CALLS),
      toolCounts:
        call.verdict.status === "allowed"
          ? { ...agent.toolCounts, allowed: agent.toolCounts.allowed + 1 }
          : { ...agent.toolCounts, refused: agent.toolCounts.refused + 1 },
      sinceCall: "",
      costAtCall: agent.usage.costMicroUsd,
    };
  });
  return { ...scored, scoring: { side: call.side, callId: call.id } };
}

/**
 * Puts the change from the round's previous score to `next` down to the
 * call that caused it, when one did (`RoundLive.scoring`).
 */
function addScore(round: RoundLive, next: Score): RoundLive {
  const { scoring, score } = round;
  const updated = { ...round, score: next };
  if (scoring === null || score === null) {
    return updated;
  }
  const delta = { red: next.red - score.red, blue: next.blue - score.blue };
  if (delta.red === 0 && delta.blue === 0) {
    return updated;
  }
  return withAgent(updated, scoring.side, (agent) => ({
    ...agent,
    tools: agent.tools.map((entry) =>
      entry.call.id === scoring.callId
        ? {
            ...entry,
            scoreDelta: {
              red: (entry.scoreDelta?.red ?? 0) + delta.red,
              blue: (entry.scoreDelta?.blue ?? 0) + delta.blue,
            },
          }
        : entry,
    ),
  }));
}

function addToolResult(
  round: RoundLive,
  event: LiveEvent,
  result: ToolResult,
): RoundLive {
  const side = (["blue", "red"] as const).find((candidate) =>
    round.agents[candidate].tools.some(
      (entry) => entry.call.id === result.call_id,
    ),
  );
  // The call was never received (a gap) or was trimmed: nothing to attach to.
  if (side === undefined) {
    return round;
  }
  const answered = withAgent(
    { ...round, scoring: { side, callId: result.call_id } },
    side,
    (agent) => ({
      ...agent,
      tools: agent.tools.map((entry) =>
        entry.call.id === result.call_id
          ? { ...entry, result, resultAt: event.at }
          : entry,
      ),
    }),
  );
  if (result.diagnosis === null) {
    return answered;
  }
  return {
    ...answered,
    diagnoses: [
      ...answered.diagnoses,
      {
        seq: event.seq,
        at: event.at,
        callId: result.call_id,
        graded: result.diagnosis,
      },
    ],
  };
}

function isKnownType(type: string): boolean {
  return (LIVE_EVENT_TYPES as readonly string[]).includes(type);
}

/** Marks a `type` this build does not know as deliberately ignored. */
function ignoreUnknown(event: never): void {
  void event;
}

/** The part of an event that only concerns its round. */
function reduceRound(round: RoundLive, event: LiveEvent): RoundLive {
  switch (event.type) {
    case "round.opened":
    case "round.finished": {
      const { data } = event;
      const at =
        event.type === "round.opened"
          ? data.opened_at
          : (data.finished_at ?? event.at);
      return enterPhase(
        {
          ...round,
          tournamentId: data.tournament_id,
          number: data.number,
          openedAt: data.opened_at,
          finishedAt: data.finished_at,
          winner: data.winner,
          score: data.score,
        },
        data.phase,
        at,
      );
    }
    case "round.phase":
      return enterPhase(round, event.data.phase, event.at);
    case "red.attack":
      return { ...round, attackedAt: event.at };
    case "agent.text":
      return withAgent(round, event.data.side, (agent) => ({
        ...agent,
        text: appendText(agent.text, event.data.text),
        sinceCall: tail(agent.sinceCall + event.data.text),
      }));
    case "tool.call":
      return addToolCall(round, event, event.data);
    case "tool.result":
      return addToolResult(round, event, event.data);
    case "llm.usage":
      return withAgent(round, event.data.side, (agent) => ({
        ...agent,
        model: event.data.model,
        usage: addUsage(agent.usage, event.data),
      }));
    case "slo.sample":
      return {
        ...round,
        // The next score change is for the time that passed.
        scoring: null,
        slo: appendCapped(
          round.slo,
          {
            seq: event.seq,
            at: event.at,
            t: Date.parse(event.at),
            sample: event.data,
          },
          MAX_SLO_POINTS,
        ),
      };
    case "score.updated":
      return addScore(round, event.data.round);
    default:
      // A newer referee: the position moves forward, nothing else changes.
      ignoreUnknown(event);
      return round;
  }
}

function reduceTournament(
  tournament: TournamentLive,
  event: LiveEvent,
): TournamentLive {
  switch (event.type) {
    case "round.opened":
    case "round.finished": {
      const id = event.data.tournament_id;
      if (tournament.id === id) {
        return tournament;
      }
      // The total seen before the tournament was named is its own; the total
      // of another tournament is not.
      return { id, score: tournament.id === null ? tournament.score : null };
    }
    case "score.updated":
      return { ...tournament, score: event.data.tournament };
    default:
      return tournament;
  }
}

function markIncomplete(
  rounds: Record<RoundId, RoundLive>,
  id: RoundId | undefined,
): void {
  const round = id === undefined ? undefined : rounds[id];
  if (round !== undefined && !round.incomplete) {
    rounds[round.id] = { ...round, incomplete: true };
  }
}

function applyEvent(current: LiveData, event: LiveEvent): LiveData {
  let data = current;
  const at = Date.parse(event.at);

  if (data.lastSeq !== null && event.seq <= data.lastSeq) {
    // A replay only repeats what was seen. A known position that carries
    // something newer than everything seen is another history.
    const restarted = data.newestAt !== null && at > data.newestAt;
    if (!restarted) {
      return { ...data, duplicates: data.duplicates + 1 };
    }
    data = {
      ...emptyLiveData(),
      duplicates: data.duplicates,
      restarts: data.restarts + 1,
    };
  }

  // Usage is accounted to the round the call was made for, which the payload
  // names; a late report can be streamed while another round is played.
  const roundId =
    event.type === "llm.usage" ? event.data.round_id : event.round_id;
  const rounds: Record<RoundId, RoundLive> = { ...data.rounds };
  let roundOrder = data.roundOrder;
  let sealedAttacks = data.sealedAttacks;
  let recentCalls = data.recentCalls;
  let gaps = data.gaps;

  if (data.lastSeq !== null && event.seq > data.lastSeq + 1) {
    gaps = appendCapped(
      gaps,
      { afterSeq: data.lastSeq, beforeSeq: event.seq, at: event.at },
      MAX_GAPS,
    );
    // The missing events belong to the round that was being played, and to
    // the round of this event unless it starts here.
    markIncomplete(rounds, roundOrder.at(-1));
    markIncomplete(rounds, roundId);
  }

  // An event of a type this build does not know says nothing about a round.
  if (isKnownType(event.type)) {
    const known = rounds[roundId];
    const round = known ?? emptyRound(roundId, event.type !== "round.opened");
    rounds[roundId] = reduceRound(round, event);

    if (event.type === "red.attack") {
      sealedAttacks = { ...sealedAttacks, [roundId]: event.data };
    }
    if (event.type === "llm.usage") {
      recentCalls = appendCapped(
        recentCalls,
        { seq: event.seq, at: event.at, usage: event.data },
        MAX_RECENT_CALLS,
      );
    }
    if (known === undefined) {
      roundOrder = [...roundOrder, roundId];
    }
    if (roundOrder.length > MAX_ROUNDS) {
      const kept: Record<RoundId, Attack> = {};
      for (const id of roundOrder.slice(0, -MAX_ROUNDS)) {
        delete rounds[id];
      }
      roundOrder = roundOrder.slice(-MAX_ROUNDS);
      for (const id of roundOrder) {
        const attack = sealedAttacks[id];
        if (attack !== undefined) {
          kept[id] = attack;
        }
      }
      sealedAttacks = kept;
    }
  }

  return {
    ...data,
    lastSeq: event.seq,
    newestAt: Number.isNaN(at)
      ? data.newestAt
      : Math.max(at, data.newestAt ?? at),
    rounds,
    roundOrder,
    sealedAttacks,
    tournament: reduceTournament(data.tournament, event),
    recentCalls,
    gaps,
  };
}

/**
 * Folds `events`, in the order they were received, into `data`.
 *
 * Idempotent on `seq`: an event whose `seq` is not greater than the last one
 * applied is dropped, so a replay from an earlier point changes nothing. A
 * hole in `seq` is recorded in `gaps` and flags the rounds it touches.
 */
export function applyEvents(
  data: LiveData,
  events: readonly LiveEvent[],
): LiveData {
  return events.reduce(applyEvent, data);
}
