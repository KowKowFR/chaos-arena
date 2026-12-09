import { describe, expect, it } from "vitest";
import { clock } from "../../../live/fixtures.ts";
import type { ToolCallLive } from "../../../live/index.ts";
import type {
  DiagnosisOutcome,
  ToolResult,
  ToolVerdict,
} from "../../../types/index.ts";
import { entryClock, searchEntry, searchOutcome } from "./searchEntry.ts";

const OPENED = Date.parse(clock(0));

function entry(
  fields: {
    tool?: string;
    args?: ToolCallLive["call"]["args"];
    verdict?: ToolVerdict;
    result?: Partial<ToolResult> | null;
    at?: string;
  } = {},
): ToolCallLive {
  const result =
    fields.result === null || fields.result === undefined
      ? null
      : {
          call_id: "call-1",
          output: "ok",
          is_error: false,
          diagnosis: null,
          ...fields.result,
        };
  return {
    seq: 12,
    at: fields.at ?? clock(13),
    call: {
      id: "call-1",
      side: "blue",
      tool: fields.tool ?? "logs",
      args: fields.args ?? { service: "tasks", lines: 50 },
      verdict: fields.verdict ?? { status: "allowed" },
    },
    result,
    resultAt: result === null ? null : clock(14),
    reason: "",
    spentMicroUsd: 0,
    scoreDelta: null,
  };
}

describe("entryClock", () => {
  it("reads the time of the call on the round clock", () => {
    expect(entryClock(clock(13), OPENED)).toBe("00:13");
    expect(entryClock(clock(461), OPENED)).toBe("07:41");
  });

  it("drops the fraction of a second", () => {
    const at = new Date(OPENED + 13_999).toISOString();

    expect(entryClock(at, OPENED)).toBe("00:13");
  });

  it("never goes below zero", () => {
    expect(entryClock(clock(-2), OPENED)).toBe("00:00");
  });

  it("is unknown without the start of the round or with a broken date", () => {
    expect(entryClock(clock(13), null)).toBeNull();
    expect(entryClock("yesterday", OPENED)).toBeNull();
  });
});

describe("searchOutcome", () => {
  it("is pending while an allowed call has no result", () => {
    expect(searchOutcome(entry(), false)).toEqual({ status: "pending" });
  });

  it("is missing when the round ended without the result", () => {
    expect(searchOutcome(entry(), true)).toEqual({ status: "missing" });
  });

  it("is the output of a call that ran", () => {
    const answered = entry({
      result: { output: "WARN timeout 2000 ms calling notifier (x14)\n" },
    });

    expect(searchOutcome(answered, false)).toEqual({
      status: "ok",
      output: "WARN timeout 2000 ms calling notifier (x14)",
    });
  });

  it("keeps the lines of an output and escapes what could disguise it", () => {
    const answered = entry({
      result: { output: "NAME  READY\r\ntasks  1/1\u001b[2K‮" },
    });

    expect(searchOutcome(answered, false)).toEqual({
      status: "ok",
      output: "NAME  READY\ntasks  1/1\\u{1b}[2K\\u{202e}",
    });
  });

  it("is an error when the tool failed to run", () => {
    const failed = entry({
      tool: "promql",
      result: { output: "prometheus unreachable", is_error: true },
    });

    expect(searchOutcome(failed, false)).toEqual({
      status: "error",
      output: "prometheus unreachable",
    });
  });

  it("is a refusal, with the reason and the message of the referee", () => {
    const refused = entry({
      tool: "scale",
      args: { service: "tasks", replicas: 40 },
      verdict: {
        status: "refused",
        reason: "out_of_bounds",
        message: "replicas must be\nbetween 1 and 5",
      },
    });

    // A refused call has no result, during the round and after it.
    for (const roundOver of [false, true]) {
      expect(searchOutcome(refused, roundOver)).toEqual({
        status: "refused",
        reason: "out_of_bounds",
        message: "replicas must be\\nbetween 1 and 5",
      });
    }
  });

  it.each<DiagnosisOutcome>(["correct", "partial", "wrong"])(
    "is a graded diagnosis when the referee graded it %s",
    (outcome) => {
      const graded = {
        diagnosis: { service: "tasks", kind: "network_latency" },
        outcome,
        attempt: 2,
        attempts_left: 1,
      } as const;
      const declared = entry({
        tool: "declare",
        args: { service: "tasks", kind: "network_latency" },
        result: { output: `${outcome}: graded`, diagnosis: graded },
      });

      expect(searchOutcome(declared, false)).toEqual({
        status: "graded",
        graded,
        output: `${outcome}: graded`,
      });
    },
  );

  it("is an error, not a grade, when a declaration failed to run", () => {
    const failed = entry({
      tool: "declare",
      result: { output: "database unavailable", is_error: true },
    });

    expect(searchOutcome(failed, false).status).toBe("error");
  });
});

describe("searchEntry", () => {
  it("joins the time, the tag, the command and what followed", () => {
    const answered = entry({ result: { output: "no error" } });

    expect(searchEntry(answered, OPENED, false)).toEqual({
      seq: 12,
      at: clock(13),
      clock: "00:13",
      tag: "logs",
      command: "tasks --tail 50",
      outcome: { status: "ok", output: "no error" },
    });
  });

  it("describes a refused call to a tool that does not exist", () => {
    const refused = entry({
      tool: "exec",
      args: { cmd: "id" },
      verdict: {
        status: "refused",
        reason: "tool_not_allowed",
        message: "exec is not a tool",
      },
    });

    expect(searchEntry(refused, null, false)).toMatchObject({
      clock: null,
      tag: "unknown",
      command: 'exec {"cmd":"id"}',
      outcome: { status: "refused", reason: "tool_not_allowed" },
    });
  });
});
