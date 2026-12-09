// Events for the tests of the live store. Not part of the app.
import type {
  EventPayload,
  Fault,
  Round,
  RoundId,
  Side,
  ToolCallId,
} from "../types/index.ts";
import type { LiveEvent } from "./contract.ts";

export const TOURNAMENT = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
export const ROUND_7 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d07";
export const ROUND_8 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d08";

const START = Date.UTC(2026, 11, 7, 14, 45, 0);

/** The instant `seconds` after the start of the fixtures' clock. */
export function clock(seconds: number): string {
  return new Date(START + seconds * 1000).toISOString();
}

type Envelope = { roundId?: RoundId; at?: string };

/**
 * An event with `seq`, in {@link ROUND_7} unless told otherwise, one second
 * after the event with the previous `seq`.
 */
export function event(
  seq: number,
  payload: EventPayload,
  { roundId = ROUND_7, at = clock(seq) }: Envelope = {},
): LiveEvent {
  return { seq, at, round_id: roundId, ...payload };
}

export function round(
  id: RoundId,
  number: number,
  fields: Partial<Round> = {},
): Round {
  return {
    id,
    tournament_id: TOURNAMENT,
    number,
    phase: "open",
    score: { red: 0, blue: 0 },
    winner: null,
    opened_at: clock(0),
    finished_at: null,
    ...fields,
  };
}

export function opened(seq: number, id: RoundId = ROUND_7, number = 7) {
  return event(
    seq,
    { type: "round.opened", data: round(id, number) },
    { roundId: id },
  );
}

export function finished(seq: number, id: RoundId = ROUND_7, number = 7) {
  const data = round(id, number, {
    phase: "finished",
    score: { red: 135, blue: -10 },
    winner: "red",
    finished_at: clock(seq),
  });
  return event(seq, { type: "round.finished", data }, { roundId: id });
}

export function text(
  seq: number,
  side: Side,
  delta: string,
  envelope?: Envelope,
) {
  return event(
    seq,
    { type: "agent.text", data: { side, text: delta } },
    envelope,
  );
}

export function attack(seq: number, envelope?: Envelope, second?: Fault) {
  return event(
    seq,
    {
      type: "red.attack",
      data: {
        kind: "network_latency",
        target: "notifier",
        intensity: 600,
        justification: "Blue missed two network faults out of six.",
        ...(second === undefined ? {} : { second }),
      },
    },
    envelope,
  );
}

export function toolCall(
  seq: number,
  id: ToolCallId,
  side: Side = "blue",
  refused = false,
) {
  return event(seq, {
    type: "tool.call",
    data: {
      id,
      side,
      tool: "logs",
      args: { service: "tasks" },
      verdict: refused
        ? {
            status: "refused",
            reason: "call_budget_exhausted",
            message: "30 calls already made",
          }
        : { status: "allowed" },
    },
  });
}

export function toolResult(seq: number, callId: ToolCallId, output = "ok") {
  return event(seq, {
    type: "tool.result",
    data: { call_id: callId, output, is_error: false, diagnosis: null },
  });
}

export function usage(
  seq: number,
  side: Side,
  roundId: RoundId = ROUND_7,
  envelope?: Envelope,
) {
  return pricedUsage(seq, side, 5000, roundId, envelope);
}

/**
 * A model call as {@link usage}, that its agent priced `costMicroUsd`
 * millionths of a US dollar.
 */
export function pricedUsage(
  seq: number,
  side: Side,
  costMicroUsd: number,
  roundId: RoundId = ROUND_7,
  envelope?: Envelope,
) {
  return event(
    seq,
    {
      type: "llm.usage",
      data: {
        round_id: roundId,
        side,
        model: `claude-${side}`,
        input_tokens: 1000,
        output_tokens: 100,
        cache_creation_input_tokens: 10,
        cache_read_input_tokens: 500,
        duration_ms: 2000,
        cost_micro_usd: costMicroUsd,
      },
    },
    envelope ?? { roundId },
  );
}

export function slo(seq: number, p95: number, envelope?: Envelope) {
  return event(
    seq,
    {
      type: "slo.sample",
      data: {
        gateway_error_rate: 0.002,
        gateway_latency_p95_ms: p95,
        service_latency_p95_ms: { gateway: p95, tasks: 98, notifier: 31 },
      },
    },
    envelope,
  );
}

export function score(seq: number, blue: number, tournamentBlue: number) {
  return event(seq, {
    type: "score.updated",
    data: {
      round: { red: 0, blue },
      tournament: { red: 400, blue: tournamentBlue },
    },
  });
}
