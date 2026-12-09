/**
 * Round logs for the tests of the Replay screen: the samples written by the
 * Rust serializer, and builders for the cases they do not cover. Not part
 * of the app.
 */
import { samples } from "../../types/generated/samples.ts";
import type {
  Attack,
  GradedDiagnosis,
  JsonValue,
  RoundLog,
  RoundOutcome,
  RoundStep,
  RoundSummary,
  Score,
  Side,
} from "../../types/index.ts";

// The samples are checked against the generated types with `satisfies`, so
// their own types are the literals; read them as the type they satisfy.
const logs: readonly RoundLog[] = samples.RoundLog as RoundLog[];

/** Round 2, finished, lost by Blue: attack, four calls of Blue, end. */
export const LOST: RoundLog = logs[0] as RoundLog;

/** Round 3, being played: two calls of Blue, the second without result. */
export const RUNNING: RoundLog = logs[1] as RoundLog;

export const ROUND_ID = LOST.summary.round.id;
export const TOURNAMENT_ID = LOST.summary.round.tournament_id;

export type ToolCallStep = Extract<RoundStep, { type: "tool_call" }>;
export type AttackStep = Extract<RoundStep, { type: "attack" }>;
export type FinishedStep = Extract<RoundStep, { type: "finished" }>;

const OPENED_AT = Date.parse(LOST.summary.round.opened_at);

/** The instant `seconds` after the round of `LOST` opened. */
function at(seconds: number): string {
  return new Date(OPENED_AT + seconds * 1000).toISOString().replace(".000", "");
}

function common(seconds: number, score: Score) {
  return {
    at: at(seconds),
    offset_ms: seconds * 1000,
    reasoning: "",
    score,
    model_ms: null,
  };
}

/** A call of `side`, allowed, that printed `ok`. */
export function callStep(
  seconds: number,
  tool: string,
  args: { [key: string]: JsonValue } = {},
  more: Partial<ToolCallStep> = {},
  side: Side = "blue",
): ToolCallStep {
  const id = `call-${seconds}`;
  return {
    ...common(seconds, { red: 0, blue: 0 }),
    actor: side,
    type: "tool_call",
    call: { id, side, tool, args, verdict: { status: "allowed" } },
    result: { call_id: id, output: "ok", is_error: false, diagnosis: null },
    useless: false,
    ...more,
  };
}

/** A diagnosis of Blue, graded `outcome`. */
export function declareStep(
  seconds: number,
  graded: Partial<GradedDiagnosis> & Pick<GradedDiagnosis, "outcome">,
  output = "",
): ToolCallStep {
  const diagnosis: GradedDiagnosis = {
    diagnosis: { service: "tasks", kind: "packet_loss" },
    attempt: 1,
    attempts_left: 2,
    ...graded,
  };
  const step = callStep(seconds, "declare", { ...diagnosis.diagnosis });
  return {
    ...step,
    result: {
      call_id: step.call.id,
      output,
      is_error: false,
      diagnosis,
    },
  };
}

/** Red's attack, applied. */
export function attackStep(
  seconds: number,
  attack: Partial<Attack> = {},
): AttackStep {
  return {
    ...common(seconds, { red: 0, blue: 0 }),
    actor: "red",
    type: "attack",
    attack: {
      kind: "packet_loss",
      target: "notifier",
      intensity: 30,
      justification: "Blue often blames the wrong service.",
      ...attack,
    },
  };
}

/** The end of the round. */
export function finishedStep(
  seconds: number,
  outcome: RoundOutcome,
  score: Score = { red: 0, blue: 0 },
): FinishedStep {
  return {
    ...common(seconds, score),
    actor: "referee",
    type: "finished",
    outcome,
  };
}

/** `steps` as the steps of a log: what the API sends, untyped. */
export function asSent(steps: readonly unknown[]): RoundStep[] {
  return steps as RoundStep[];
}

/**
 * The log of `LOST` with other steps, another summary or another analysis.
 * `summary` and `round` are merged into the sample's.
 */
export function logOf({
  steps = LOST.steps,
  summary = {},
  round = {},
  analysis = LOST.analysis,
}: {
  steps?: readonly unknown[];
  summary?: Partial<RoundSummary>;
  round?: Partial<RoundSummary["round"]>;
  analysis?: string | null;
} = {}): RoundLog {
  return {
    ...LOST,
    summary: {
      ...LOST.summary,
      ...summary,
      round: { ...LOST.summary.round, ...round },
    },
    steps: asSent(steps),
    analysis,
  };
}

/** A finished round that ended with `outcome`, won by `winner`. */
export function endedLog(
  outcome: RoundOutcome,
  winner: Side | null,
  attack: Attack | null = LOST.summary.attack,
): RoundLog {
  const steps: RoundStep[] = [
    ...(attack === null ? [] : [attackStep(64, attack)]),
    callStep(101, "promql", { query: "up" }),
    finishedStep(364, outcome, { red: 10, blue: 20 }),
  ];
  return logOf({
    steps,
    summary: { outcome, attack },
    round: { winner },
  });
}
