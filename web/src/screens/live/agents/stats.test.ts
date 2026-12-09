import { describe, expect, it } from "vitest";
import type { ToolCallLive, UsageTotals } from "../../../live/index.ts";
import {
  countActions,
  formatCount,
  formatDuration,
  totalInputTokens,
} from "./stats.ts";

function call(tool: string, refused = false): ToolCallLive {
  return {
    seq: 1,
    at: "2026-12-07T14:45:00Z",
    call: {
      id: `call-${tool}`,
      side: "blue",
      tool,
      args: {},
      verdict: refused
        ? {
            status: "refused",
            reason: "action_limit_reached",
            message: "4 actions already made",
          }
        : { status: "allowed" },
    },
    result: null,
    resultAt: null,
    reason: "",
    spentMicroUsd: 0,
    scoreDelta: null,
  };
}

describe("agent card numbers", () => {
  it("count every input token the model read, cached or not", () => {
    const usage: UsageTotals = {
      calls: 2,
      inputTokens: 1200,
      outputTokens: 300,
      cacheCreationInputTokens: 50,
      cacheReadInputTokens: 4000,
      durationMs: 3100,
      costMicroUsd: 9000,
    };

    expect(totalInputTokens(usage)).toBe(5250);
  });

  it("count the actions the referee allowed, and nothing else", () => {
    const calls = [
      call("promql"),
      call("restart"),
      call("scale", true),
      call("declare"),
      call("rollback"),
      call("set_memory_limit"),
      call("exec", true),
    ];

    expect(countActions(calls)).toBe(3);
    expect(countActions([])).toBe(0);
  });

  it("write counts with thousands separators", () => {
    expect(formatCount(0)).toBe("0");
    expect(formatCount(12345)).toBe("12\u202f345");
    expect(formatCount(1234567)).toBe("1\u202f234\u202f567");
  });

  it("write a duration in seconds under a minute, in minutes from there", () => {
    expect(formatDuration(0)).toBe("0,0 s");
    expect(formatDuration(3100)).toBe("3,1 s");
    expect(formatDuration(59_940)).toBe("59,9 s");
    expect(formatDuration(59_960)).toBe("1 min 00 s");
    expect(formatDuration(65_000)).toBe("1 min 05 s");
    expect(formatDuration(754_000)).toBe("12 min 34 s");
  });
});
