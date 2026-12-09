import { describe, expect, it } from "vitest";
import type { ToolCallLive } from "../../../live/index.ts";
import type { GradedDiagnosis, ToolVerdict } from "../../../types/index.ts";
import {
  MAX_EVIDENCE,
  buildSteps,
  parseSealedSteps,
  verdictOf,
} from "./steps.ts";

const OPENED = Date.UTC(2026, 11, 7, 14, 45, 0);
const at = (second: number) => new Date(OPENED + second * 1000).toISOString();

function entry(
  seq: number,
  tool: string,
  args: Record<string, string | number> = {},
  fields: Partial<ToolCallLive> & { verdict?: ToolVerdict } = {},
): ToolCallLive {
  return {
    seq,
    at: at(seq),
    call: {
      id: `call-${seq}`,
      side: "blue",
      tool,
      args,
      verdict: fields.verdict ?? { status: "allowed" },
    },
    result: null,
    resultAt: null,
    reason: "",
    spentMicroUsd: 0,
    scoreDelta: null,
    ...fields,
  };
}

function answered(
  base: ToolCallLive,
  output: string,
  extra: { is_error?: boolean; diagnosis?: GradedDiagnosis } = {},
): ToolCallLive {
  return {
    ...base,
    result: {
      call_id: base.call.id,
      output,
      is_error: extra.is_error ?? false,
      diagnosis: extra.diagnosis ?? null,
    },
    resultAt: base.at,
  };
}

describe("verdictOf", () => {
  it("names the referee's word for each outcome", () => {
    expect(verdictOf({ status: "pending" })).toBe("running");
    expect(verdictOf({ status: "missing" })).toBe("missing");
    expect(
      verdictOf({ status: "refused", reason: "out_of_bounds", message: "" }),
    ).toBe("refused");
    expect(verdictOf({ status: "error", output: "" })).toBe("failed");
    expect(verdictOf({ status: "ok", output: "" })).toBe("allowed");
  });
});

describe("buildSteps", () => {
  it("joins each call with its command, reason, verdict, points and cost", () => {
    const [step] = buildSteps(
      [
        answered(
          entry(
            13,
            "logs",
            { service: "tasks", lines: 50 },
            {
              reason: "Which service?",
              spentMicroUsd: 1200,
              scoreDelta: { red: 0, blue: 20 },
            },
          ),
          "WARN timeout",
        ),
      ],
      OPENED,
      false,
    );

    expect(step).toMatchObject({
      seq: 13,
      clock: "00:13",
      tag: "logs",
      command: "tasks --tail 50",
      reason: "Which service?",
      verdict: "allowed",
      outcome: { status: "ok", output: "WARN timeout" },
      scoreDelta: { red: 0, blue: 20 },
      spentMicroUsd: 1200,
      declaration: null,
    });
  });

  it("settles a call without result when the round is over", () => {
    const calls = [entry(2, "pods")];

    expect(buildSteps(calls, OPENED, false)[0].verdict).toBe("running");
    expect(buildSteps(calls, OPENED, true)[0].verdict).toBe("missing");
  });

  it("rests a declaration on the observations since the previous one", () => {
    const diagnosis = { service: "tasks", kind: "pod_kill" } as const;
    const graded: GradedDiagnosis = {
      diagnosis,
      outcome: "partial",
      attempt: 1,
      attempts_left: 2,
    };
    const steps = buildSteps(
      [
        entry(1, "pods"),
        entry(
          2,
          "scale",
          { service: "tasks", replicas: 9 },
          {
            verdict: {
              status: "refused",
              reason: "out_of_bounds",
              message: "",
            },
          },
        ),
        entry(3, "restart", { service: "tasks" }),
        answered(entry(4, "declare", diagnosis), "partial", {
          diagnosis: graded,
        }),
        ...Array.from({ length: MAX_EVIDENCE + 1 }, (_, index) =>
          entry(5 + index, "promql", { query: `q${index}` }),
        ),
        entry(20, "declare", diagnosis),
      ],
      OPENED,
      false,
    );

    // Refused calls and actions are not evidence.
    expect(steps[3].declaration).toEqual({
      service: "tasks",
      kind: "pod_kill",
      evidence: [{ seq: 1, tag: "k8s", command: "get pods -n arena" }],
      evidenceCount: 1,
      graded,
    });
    const last = steps.at(-1)?.declaration;
    expect(last?.evidence.map((item) => item.command)).toEqual([
      "q1",
      "q2",
      "q3",
      "q4",
    ]);
    expect(last?.evidenceCount).toBe(MAX_EVIDENCE + 1);
    expect(last?.graded).toBeNull();
  });

  it("reads missing declared fields as empty", () => {
    const [step] = buildSteps([entry(1, "declare", { kind: 3 })], null, false);

    expect(step.declaration).toMatchObject({ service: "", kind: "" });
    expect(step.clock).toBeNull();
  });
});

describe("parseSealedSteps", () => {
  it("reads the steps a sealed side may show", () => {
    expect(
      parseSealedSteps(
        `4|${at(4)}|observe|done;7|${at(7)}|act|running`,
        OPENED,
      ),
    ).toEqual([
      { seq: 4, at: at(4), clock: "00:04", mode: "observe", status: "done" },
      { seq: 7, at: at(7), clock: "00:07", mode: "act", status: "running" },
    ]);
  });

  it("reads nothing from an empty string, and skips what it does not know", () => {
    expect(parseSealedSteps("", OPENED)).toEqual([]);
    expect(parseSealedSteps(`1|${at(1)}|sing|done`, OPENED)).toEqual([]);
  });
});
