/**
 * The state line of an agent card ("Thinking…", "Investigating · 3
 * searches", "Waiting for green"): what a side is doing right now.
 *
 * The stream does not send it. It is derived here, from what the store
 * knows, and nowhere else. The rules are checked in this order:
 *
 * | Side | When                                              | State             |
 * | ---- | ------------------------------------------------- | ----------------- |
 * | both | first connection being opened                     | `connecting`      |
 * | both | connection lost                                   | `disconnected`    |
 * | both | connected, no round                               | `no_round`        |
 * | both | round finished, won by the side                   | `won`             |
 * | both | round finished, won by the other side             | `lost`            |
 * | both | round finished without a winner                   | `no_winner`       |
 * | both | phase not received, writing                       | `thinking`        |
 * | both | phase not received, silent                        | `waiting`         |
 * | Red  | Blue found the fault, the SLOs are recovering     | `waiting_result`  |
 * | Red  | attack applied, Blue at work                      | `watching_impact` |
 * | Red  | its turn (`attack`), attack not applied yet       | `thinking`        |
 * | Red  | calm, writing                                     | `thinking`        |
 * | Red  | calm, silent                                      | `waiting_turn`    |
 * | Blue | correct diagnosis, the SLOs are recovering        | `waiting_green`   |
 * | Blue | nothing received from it in the round             | `not_started`     |
 * | Blue | before the fault is active                        | `watching`        |
 * | Blue | after its first action or diagnosis               | `repairing`       |
 * | Blue | fault active, at least one search                 | `investigating`   |
 * | Blue | fault active, no search yet                       | `watching`        |
 *
 * "Fault active" is the phase `in_progress`; the first action or diagnosis
 * is `repairStarted` (header/phaseTimeline.ts), the rule that also moves the
 * phase timeline from Detection to Repair.
 */
import type { ConnectionStatus } from "../../../live/index.ts";
import type { Phase, Side } from "../../../types/index.ts";

export type AgentStateKind =
  | "connecting"
  | "disconnected"
  | "no_round"
  | "waiting"
  | "not_started"
  | "waiting_turn"
  | "thinking"
  | "watching_impact"
  | "waiting_result"
  | "watching"
  | "investigating"
  | "repairing"
  | "waiting_green"
  | "won"
  | "lost"
  | "no_winner";

/**
 * Color of the dot: the color of the side while it is the one at work,
 * green for a good outcome, muted otherwise. The label always says the same
 * in words.
 */
export type AgentTone = "side" | "success" | "muted";

export type AgentStateInput = {
  side: Side;
  /** State of the link to the referee. */
  connection: ConnectionStatus;
  /** Whether the stream has named a round. */
  hasRound: boolean;
  /** Phase of the round; `null` when it was not received. */
  phase: Phase | null;
  /** Winner of the round, once it is finished. */
  winner: Side | null;
  /** Whether Red's attack was applied. */
  attacked: boolean;
  /** Whether text of the side is arriving (`writing.ts`). */
  writing: boolean;
  /**
   * Whether anything was received from the side in the round: text, a model
   * call or a tool call.
   */
  started: boolean;
  /** Tool calls of the side the referee allowed in the round. */
  allowedCalls: number;
  /** `repairStarted` (header/phaseTimeline.ts) for the round. */
  repairStarted: boolean;
};

export type AgentState = {
  kind: AgentStateKind;
  tone: AgentTone;
  /**
   * Searches made, for `investigating`: before its first action or
   * diagnosis, every call of Blue that the referee allowed is a search.
   */
  searches: number;
  /** Whether the side is writing right now: the dot pulses. */
  live: boolean;
};

const TONES: Record<AgentStateKind, AgentTone> = {
  connecting: "muted",
  disconnected: "muted",
  no_round: "muted",
  waiting: "muted",
  not_started: "muted",
  waiting_turn: "muted",
  thinking: "side",
  watching_impact: "muted",
  waiting_result: "muted",
  watching: "side",
  investigating: "side",
  repairing: "side",
  waiting_green: "success",
  won: "success",
  lost: "muted",
  no_winner: "muted",
};

/** The states in which the side is not at work: its dot never pulses. */
const AT_REST: ReadonlySet<AgentStateKind> = new Set([
  "connecting",
  "disconnected",
  "no_round",
  "won",
  "lost",
  "no_winner",
]);

function redKind(input: AgentStateInput, phase: Phase): AgentStateKind {
  if (phase === "recovering") {
    return "waiting_result";
  }
  // `in_progress` means the fault is active, even when the event that says
  // the attack was applied was lost.
  if (input.attacked || phase === "in_progress") {
    return "watching_impact";
  }
  if (phase === "attack") {
    return "thinking";
  }
  return input.writing ? "thinking" : "waiting_turn";
}

function blueKind(input: AgentStateInput, phase: Phase): AgentStateKind {
  if (phase === "recovering") {
    return "waiting_green";
  }
  if (!input.started) {
    return "not_started";
  }
  if (phase !== "in_progress") {
    return "watching";
  }
  if (input.repairStarted) {
    return "repairing";
  }
  return input.allowedCalls > 0 ? "investigating" : "watching";
}

function kindOf(input: AgentStateInput): AgentStateKind {
  // The connection decides first, as in the header: while it is down, what
  // the store holds may be stale.
  if (input.connection === "reconnecting") {
    return "disconnected";
  }
  // `closed` only lasts until the screen has opened the stream.
  if (input.connection !== "open") {
    return "connecting";
  }
  if (!input.hasRound) {
    return "no_round";
  }
  if (input.phase === "finished") {
    if (input.winner === null) {
      return "no_winner";
    }
    return input.winner === input.side ? "won" : "lost";
  }
  if (input.phase === null) {
    return input.writing ? "thinking" : "waiting";
  }
  return input.side === "red"
    ? redKind(input, input.phase)
    : blueKind(input, input.phase);
}

/** What the state line of `input.side` says. */
export function agentState(input: AgentStateInput): AgentState {
  const kind = kindOf(input);
  return {
    kind,
    tone: TONES[kind],
    searches: input.allowedCalls,
    live: input.writing && !AT_REST.has(kind),
  };
}
