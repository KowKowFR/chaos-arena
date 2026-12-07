import { describe, expect, expectTypeOf, it } from "vitest";
import { samples } from "./generated/samples.ts";
import type {
  Attack,
  DiagnosisOutcome,
  Event,
  EventPayload,
  FaultKind,
  JsonValue,
  LlmUsage,
  Phase,
  RefusalReason,
  Round,
  RoundId,
  Service,
  Side,
  SloSample,
  ToolCall,
  ToolCallId,
  ToolKind,
  ToolName,
  ToolResult,
  ToolVerdict,
  TournamentId,
} from "./index.ts";

// `samples` holds JSON written by the Rust serializer. The file that declares
// it only compiles when every sample satisfies the generated type, so the
// build (`tsc -b`) is what proves that the types describe the real JSON. The
// tests below add what a sample cannot show on its own: that the unions are
// complete, that nothing is wider than intended, and that an event narrows.

/** Parses a line of the event stream the way the app does. */
function parseEvent(line: string): Event {
  return JSON.parse(line) as Event;
}

function unreachable(value: never): never {
  throw new Error(`unhandled value: ${JSON.stringify(value)}`);
}

/** One line of text per event; reads `data` after narrowing on `type`. */
function headline(event: Event): string {
  switch (event.type) {
    case "round.opened":
      return `round ${event.data.number} opened`;
    case "round.phase":
      return `phase ${event.data.phase}`;
    case "round.finished":
      return `round ${event.data.number} won by ${event.data.winner ?? "nobody"}`;
    case "red.attack":
      return `${event.data.kind} on ${event.data.target}`;
    case "agent.text":
      return `${event.data.side}: ${event.data.text}`;
    case "tool.call":
      return `${event.data.side} calls ${event.data.tool}: ${event.data.verdict.status}`;
    case "tool.result":
      return event.data.is_error ? "tool failed" : event.data.output;
    case "llm.usage":
      return `${event.data.input_tokens + event.data.output_tokens} tokens`;
    case "slo.sample":
      return `p95 ${event.data.gateway_latency_p95_ms ?? "unknown"} ms`;
    case "score.updated":
      return `${event.data.tournament.red} to ${event.data.tournament.blue}`;
    default:
      return unreachable(event);
  }
}

describe("Event", () => {
  it("narrows `data` on `type` for events parsed from the stream", () => {
    const phase = parseEvent(
      '{"seq":42,"at":"2026-12-07T14:45:08Z",' +
        '"round_id":"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",' +
        '"type":"round.phase","data":{"phase":"in_progress"}}',
    );
    const refusedCall = parseEvent(
      '{"seq":43,"at":"2026-12-07T14:45:09.500Z",' +
        '"round_id":"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",' +
        '"type":"tool.call","data":{' +
        '"id":"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02","side":"red",' +
        '"tool":"exec","args":{"cmd":"rm -rf /"},' +
        '"verdict":{"status":"refused","reason":"tool_not_allowed",' +
        '"message":"exec is not a Red tool"}}}',
    );

    expect(headline(phase)).toBe("phase in_progress");
    expect(headline(refusedCall)).toBe("red calls exec: refused");

    if (refusedCall.type !== "tool.call") {
      throw new Error("expected a tool call");
    }
    expectTypeOf(refusedCall.data).toEqualTypeOf<ToolCall>();
    const { verdict } = refusedCall.data;
    if (verdict.status !== "refused") {
      throw new Error("expected a refusal");
    }
    expectTypeOf(verdict.reason).toEqualTypeOf<RefusalReason>();
    expect(verdict.reason).toBe("tool_not_allowed");
  });

  it("does not give access to `data` before narrowing", () => {
    const event: Event = samples.Event[0];

    // @ts-expect-error -- `text` only exists on the data of `agent.text`
    expect(event.data.text).toBeUndefined();
    expect(event.type).toBe("round.opened");
  });

  it("rejects a payload that does not belong to its type", () => {
    const mismatched = {
      seq: 1,
      at: "2026-12-07T14:45:08Z",
      round_id: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
      type: "round.phase",
      data: { side: "blue", text: "Which service is slow?" },
    } as const;

    expectTypeOf(mismatched).not.toExtend<Event>();
    expectTypeOf<{ type: "round.paused"; data: object }>().not.toExtend<
      Pick<Event, "type" | "data">
    >();
  });

  it("handles every event the Rust side can write", () => {
    expect(samples.Event.map(headline)).toEqual([
      "round 7 opened",
      "phase recovering",
      "network_latency on notifier",
      "blue: The p95 is above 300 ms. Which service is slow?",
      "blue calls logs: allowed",
      "WARN timeout 2000 ms calling notifier (x14)",
      "3360 tokens",
      "p95 660 ms",
      "427 to 598",
      "round 7 won by red",
    ]);
  });

  it("has exactly the event types the Rust side writes", () => {
    type Sampled = (typeof samples.Event)[number]["type"];
    expectTypeOf<Sampled>().toEqualTypeOf<Event["type"]>();
    expectTypeOf<(typeof samples.EventPayload)[number]["type"]>().toEqualTypeOf<
      EventPayload["type"]
    >();

    const types = samples.Event.map((event) => event.type);
    expect(new Set(types).size).toBe(types.length);
    expect(types).toHaveLength(10);
  });

  it("is one flat object: the envelope next to `type` and `data`", () => {
    expectTypeOf<keyof Event>().toEqualTypeOf<
      "seq" | "at" | "round_id" | "type" | "data"
    >();
    expectTypeOf<Pick<Event, "type" | "data">>().toEqualTypeOf<
      Pick<EventPayload, "type" | "data">
    >();

    for (const event of samples.Event) {
      expect(Object.keys(event)).toEqual([
        "seq",
        "at",
        "round_id",
        "type",
        "data",
      ]);
    }
  });
});

describe("scalars", () => {
  it("reads 64-bit integers as numbers, not as bigints", () => {
    expectTypeOf<Event["seq"]>().toEqualTypeOf<number>();
    expectTypeOf<LlmUsage["input_tokens"]>().toEqualTypeOf<number>();
    expectTypeOf<LlmUsage["duration_ms"]>().toEqualTypeOf<number>();
    expectTypeOf<LlmUsage["cost_micro_usd"]>().toEqualTypeOf<number>();

    for (const usage of samples.LlmUsage) {
      const total: number =
        usage.input_tokens +
        usage.output_tokens +
        usage.cache_creation_input_tokens +
        usage.cache_read_input_tokens;

      expect(Number.isSafeInteger(total)).toBe(true);
      expect(Number.isSafeInteger(usage.cost_micro_usd)).toBe(true);
    }
    for (const event of samples.Event) {
      expect(Number.isSafeInteger(event.seq)).toBe(true);
    }
  });

  it("reads identifiers as UUID strings", () => {
    expectTypeOf<RoundId>().toEqualTypeOf<string>();
    expectTypeOf<TournamentId>().toEqualTypeOf<string>();
    expectTypeOf<ToolCallId>().toEqualTypeOf<string>();

    const uuid = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
    const ids = [
      ...samples.RoundId,
      ...samples.TournamentId,
      ...samples.ToolCallId,
    ];
    for (const id of ids) {
      expect(id).toMatch(uuid);
    }
  });

  it("reads timestamps as RFC 3339 strings", () => {
    expectTypeOf<Event["at"]>().toEqualTypeOf<string>();
    expectTypeOf<Round["opened_at"]>().toEqualTypeOf<string>();
    expectTypeOf<Round["finished_at"]>().toEqualTypeOf<string | null>();

    const [opened, finished] = samples.Round;
    expect(new Date(opened.opened_at).toISOString()).toBe(
      "2026-12-07T14:45:00.000Z",
    );
    expect(finished.finished_at).toBe("2026-12-07T14:55:00.250Z");
  });

  it("always has optional fields, as null when they are empty", () => {
    expectTypeOf<Round["winner"]>().toEqualTypeOf<Side | null>();
    expectTypeOf<Attack["intensity"]>().toEqualTypeOf<number | null>();
    expectTypeOf<ToolResult["diagnosis"]>().toExtend<object | null>();
    expectTypeOf<SloSample["gateway_error_rate"]>().toEqualTypeOf<
      number | null
    >();

    const [opened] = samples.Round;
    expect(opened).toHaveProperty("winner", null);
    expect(opened).toHaveProperty("finished_at", null);
    expect(samples.Attack[1]).toHaveProperty("intensity", null);
    expect(samples.ToolResult[0]).toHaveProperty("diagnosis", null);
  });
});

describe("string enums", () => {
  it("have exactly the values the Rust side writes", () => {
    expectTypeOf<(typeof samples.Side)[number]>().toEqualTypeOf<Side>();
    expectTypeOf<(typeof samples.Service)[number]>().toEqualTypeOf<Service>();
    expectTypeOf<(typeof samples.Phase)[number]>().toEqualTypeOf<Phase>();
    expectTypeOf<
      (typeof samples.FaultKind)[number]
    >().toEqualTypeOf<FaultKind>();
    expectTypeOf<(typeof samples.ToolKind)[number]>().toEqualTypeOf<ToolKind>();
    expectTypeOf<
      (typeof samples.RefusalReason)[number]
    >().toEqualTypeOf<RefusalReason>();
    expectTypeOf<
      (typeof samples.DiagnosisOutcome)[number]
    >().toEqualTypeOf<DiagnosisOutcome>();
    expectTypeOf<
      (typeof samples.ToolVerdict)[number]["status"]
    >().toEqualTypeOf<ToolVerdict["status"]>();

    expect(samples.Side).toEqual(["red", "blue"]);
    expect(samples.Phase).toEqual([
      "open",
      "attack",
      "in_progress",
      "recovering",
      "finished",
    ]);
    expect(samples.FaultKind).toHaveLength(8);
  });
});

describe("tool calls", () => {
  it("accept any string as a tool name", () => {
    expectTypeOf<ToolName>().toEqualTypeOf<string>();

    expect(samples.ToolName).toContain("set_memory_limit");
    expect(samples.ToolName).toContain("exec");
  });

  it("carry their arguments as a JSON object", () => {
    expectTypeOf<ToolCall["args"]>().toEqualTypeOf<Record<string, JsonValue>>();

    const [logs, pods] = samples.ToolCall;
    expect(logs.args).toEqual({ service: "tasks", lines: 50 });
    expect(pods.args).toEqual({});
  });

  it("narrow a verdict on its status", () => {
    const messages = samples.ToolVerdict.map((verdict: ToolVerdict) =>
      verdict.status === "refused"
        ? `${verdict.reason}: ${verdict.message}`
        : verdict.status,
    );

    expect(messages).toEqual([
      "allowed",
      "out_of_bounds: replicas must be between 1 and 5",
    ]);
  });
});

describe("SLO samples", () => {
  it("leave out the services that have no value", () => {
    expectTypeOf<SloSample["service_latency_p95_ms"]>().toEqualTypeOf<{
      gateway?: number;
      tasks?: number;
      notifier?: number;
    }>();

    const [all, some, none] = samples.SloSample;
    expect(Object.keys(all.service_latency_p95_ms)).toEqual([
      "gateway",
      "tasks",
      "notifier",
    ]);
    expect(some.service_latency_p95_ms).toEqual({ notifier: 31.5 });
    expect(none.service_latency_p95_ms).toEqual({});
  });
});
