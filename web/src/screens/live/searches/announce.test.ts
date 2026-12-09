import { describe, expect, it } from "vitest";
import type { ToolCallLive } from "../../../live/index.ts";
import type { GradedDiagnosis, RefusalReason } from "../../../types/index.ts";
import { announcement } from "./announce.ts";

function call(seq: number, tool: string, refused?: RefusalReason) {
  const entry: ToolCallLive = {
    seq,
    at: "2026-12-07T14:45:00Z",
    call: {
      id: `call-${seq}`,
      side: "blue",
      tool,
      args: {},
      verdict:
        refused === undefined
          ? { status: "allowed" }
          : { status: "refused", reason: refused, message: "no" },
    },
    result: null,
    resultAt: null,
    reason: "",
    spentMicroUsd: 0,
    scoreDelta: null,
  };
  return entry;
}

function answered(
  entry: ToolCallLive,
  fields: { is_error?: boolean; diagnosis?: GradedDiagnosis } = {},
): ToolCallLive {
  return {
    ...entry,
    result: {
      call_id: entry.call.id,
      output: "x".repeat(2000),
      is_error: fields.is_error ?? false,
      diagnosis: fields.diagnosis ?? null,
    },
    resultAt: entry.at,
  };
}

function graded(
  outcome: GradedDiagnosis["outcome"],
  attemptsLeft: number,
): GradedDiagnosis {
  return {
    diagnosis: { service: "tasks", kind: "packet_loss" },
    outcome,
    attempt: 3 - attemptsLeft,
    attempts_left: attemptsLeft,
  };
}

describe("announcement", () => {
  it("says nothing when nothing changed", () => {
    const calls = [call(1, "promql")];

    expect(announcement([], [])).toBe("");
    expect(announcement(calls, calls)).toBe("");
  });

  it("names the tool of a new call", () => {
    expect(announcement([], [call(1, "promql")])).toBe("Blue a appelé promql.");
    expect(
      announcement([call(1, "promql")], [call(1, "promql"), call(3, "logs")]),
    ).toBe("Blue a appelé logs.");
  });

  it("says a refusal with its reason", () => {
    expect(announcement([], [call(1, "scale", "out_of_bounds")])).toBe(
      "L'appel de Blue à scale a été refusé : hors limites.",
    );
  });

  it("counts several calls received together", () => {
    const next = [call(1, "promql"), call(2, "pods"), call(3, "logs")];

    expect(announcement([], next)).toBe(
      "3 nouveaux appels de Blue, le dernier à logs.",
    );
  });

  it("says nothing of an ordinary result, whatever its length", () => {
    const pending = call(1, "pods");

    expect(announcement([pending], [answered(pending)])).toBe("");
  });

  it("says that a call failed", () => {
    const pending = call(1, "promql");

    expect(
      announcement([pending], [answered(pending, { is_error: true })]),
    ).toBe("promql a échoué.");
  });

  it("counts several failures received together", () => {
    const first = call(1, "promql");
    const second = call(2, "logs");

    expect(
      announcement(
        [first, second],
        [
          answered(first, { is_error: true }),
          answered(second, { is_error: true }),
        ],
      ),
    ).toBe("2 appels ont échoué.");
  });

  it.each([
    ["correct", 1, "Diagnostic noté correct, 1 tentative restante."],
    ["partial", 2, "Diagnostic noté partiel, 2 tentatives restantes."],
    ["wrong", 0, "Diagnostic noté faux, plus aucune tentative."],
  ] as const)("says a diagnosis graded %s", (outcome, left, sentence) => {
    const pending = call(1, "declare");

    expect(
      announcement(
        [pending],
        [answered(pending, { diagnosis: graded(outcome, left) })],
      ),
    ).toBe(sentence);
  });

  it("says a call and its result when both are received together", () => {
    const declared = answered(call(2, "declare"), {
      diagnosis: graded("partial", 2),
    });

    expect(announcement([call(1, "logs")], [call(1, "logs"), declared])).toBe(
      "Blue a appelé declare. Diagnostic noté partiel, 2 tentatives restantes.",
    );
  });

  it("does not repeat a result that was already there", () => {
    const failed = answered(call(1, "promql"), { is_error: true });

    expect(announcement([failed], [failed, call(2, "logs")])).toBe(
      "Blue a appelé logs.",
    );
  });

  it("says the name of an unknown tool as short plain text", () => {
    const tool = `exec\n${"x".repeat(200)}`;
    const sentence = announcement([], [call(1, tool, "tool_not_allowed")]);

    expect(sentence).toContain("exec\\n");
    expect(sentence).not.toContain("\n");
    expect(sentence.length).toBeLessThan(100);
  });
});
