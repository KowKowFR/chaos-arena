import { describe, expect, it } from "vitest";
import { formatCommand } from "../../format/command.ts";
import { messages } from "../../i18n/index.ts";
import {
  LOST,
  attackStep,
  callStep,
  declareStep,
  finishedStep,
} from "./fixtures.ts";
import { stepPanel } from "./panel.ts";
import { readSteps } from "./steps.ts";

describe("stepPanel", () => {
  it("prints a call as the Live screen does: its tag and its command", () => {
    const step = callStep(10, "logs", { service: "tasks", lines: 50 });

    expect(stepPanel(step, true)).toEqual({
      type: "call",
      tag: "logs",
      command: "tasks --tail 50",
      result: { status: "ok", output: "ok" },
    });
    expect(stepPanel(step, true)).toMatchObject({
      command: formatCommand("logs", step.call.args),
    });
  });

  it("prints the calls of the sample round", () => {
    const panels = readSteps(LOST.steps).map((step) => stepPanel(step, true));

    expect(
      panels.map(
        (panel) =>
          panel && [
            panel.type,
            "tag" in panel ? panel.tag : null,
            panel.command,
          ],
      ),
    ).toEqual([
      ["attack", null, "type=packet_loss target=notifier intensity=30"],
      ["call", "promql", "sum by (service) (rate(http_errors[30s]))"],
      ["call", "action", "restart tasks"],
      ["call", "declare", "declare(service=tasks, kind=packet_loss)"],
      ["call", "declare", "declare(service=tasks, kind=network_latency)"],
      null,
    ]);
  });

  it("prints the attack with Red's reason, and no unit for the intensity", () => {
    expect(stepPanel(attackStep(4), true)).toEqual({
      type: "attack",
      command: "type=packet_loss target=notifier intensity=30",
      why: "Blue often blames the wrong service.",
    });
    expect(
      stepPanel(attackStep(4, { intensity: null, justification: "  " }), true),
    ).toEqual({
      type: "attack",
      command: "type=packet_loss target=notifier",
      why: null,
    });
  });

  it("prints both lines of a combined attack", () => {
    expect(
      stepPanel(
        attackStep(4, {
          second: { kind: "http_error", target: "tasks", intensity: null },
        }),
        true,
      ),
    ).toEqual({
      type: "attack",
      command:
        "type=packet_loss target=notifier intensity=30 + type=http_error target=tasks",
      why: "Blue often blames the wrong service.",
    });
  });

  it("has no panel for the end of the round, which is no call", () => {
    expect(stepPanel(finishedStep(300, "recovered"), true)).toBeNull();
  });

  it("says a call is running while the round is played, and missing after", () => {
    const pending = { ...callStep(10, "pods"), result: null };

    expect(stepPanel(pending, false)).toMatchObject({
      result: { status: "running" },
    });
    expect(stepPanel(pending, true)).toMatchObject({
      result: { status: "missing" },
    });
  });

  it("gives the reason and the message of a refusal", () => {
    const refused = {
      ...callStep(10, "scale", { service: "tasks", replicas: 40 }),
      call: {
        ...callStep(10, "scale", { service: "tasks", replicas: 40 }).call,
        verdict: {
          status: "refused" as const,
          reason: "out_of_bounds" as const,
          message: "replicas must be between 1 and 5",
        },
      },
      result: null,
    };

    expect(stepPanel(refused, true)).toMatchObject({
      tag: "action",
      command: "scale tasks --replicas 40",
      result: {
        status: "refused",
        text: "hors limites : replicas must be between 1 and 5",
      },
    });
  });

  it("names a refusal it does not know, without a message", () => {
    const refused = {
      ...callStep(10, "exec"),
      call: {
        ...callStep(10, "exec").call,
        verdict: { status: "refused", reason: "rate_limited", message: "" },
      },
      result: null,
    };

    expect(stepPanel(refused as never, true)).toMatchObject({
      tag: "unknown",
      result: { status: "refused", text: "rate limited" },
    });
  });

  it("prints a failure with its output", () => {
    const failed = callStep(10, "promql", { query: "up" });
    failed.result = {
      ...failed.result!,
      is_error: true,
      output: "prometheus unreachable",
    };

    expect(stepPanel(failed, true)).toMatchObject({
      result: { status: "error", output: "prometheus unreachable" },
    });
  });

  it.each([
    ["correct", "correct"],
    ["partial", "partial"],
    ["wrong", "wrong"],
  ] as const)("prints a %s diagnosis with its grade", (outcome, tone) => {
    const step = declareStep(
      20,
      { outcome, attempt: 2, attempts_left: 1 },
      "graded by the referee",
    );

    expect(stepPanel(step, true)).toMatchObject({
      tag: "declare",
      result: {
        status: "graded",
        tone,
        grade: messages.replay.panel.grades[outcome],
        detail:
          "Perte de paquets sur tasks · tentative 2 · 1 tentative restante",
        output: "graded by the referee",
      },
    });
  });

  it("prints the last attempt and a grade it does not know", () => {
    const step = declareStep(20, {
      outcome: "correct",
      attempt: 3,
      attempts_left: 0,
    });
    step.result!.diagnosis = {
      ...step.result!.diagnosis!,
      outcome: "almost" as never,
    };

    expect(stepPanel(step, true)).toMatchObject({
      result: {
        status: "graded",
        tone: "unknown",
        grade: "almost",
        detail:
          "Perte de paquets sur tasks · tentative 3 · plus aucune tentative",
      },
    });
  });

  it("keeps the line breaks of an output, and nothing that could hide them", () => {
    const step = callStep(10, "logs", { service: "tasks" });
    step.result = {
      ...step.result!,
      output: "WARN timeout\r\nWARN reset\u001b[31m\n\n",
    };

    expect(stepPanel(step, true)).toMatchObject({
      result: { status: "ok", output: "WARN timeout\nWARN reset\\u{1b}[31m" },
    });
  });

  it("prints an output that is not text as empty", () => {
    const step = callStep(10, "logs", { service: "tasks" });
    step.result = { ...step.result!, output: 42 as never };

    expect(stepPanel(step, true)).toMatchObject({
      result: { status: "ok", output: "" },
    });
  });
});
