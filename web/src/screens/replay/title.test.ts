import { describe, expect, it } from "vitest";
import type { RoundOutcome } from "../../types/index.ts";
import {
  LOST,
  attackStep,
  callStep,
  declareStep,
  finishedStep,
} from "./fixtures.ts";
import { readSteps } from "./steps.ts";
import { stepTitle } from "./title.ts";

describe("stepTitle", () => {
  it("names each step of the sample round", () => {
    expect(readSteps(LOST.steps).map(stepTitle)).toEqual([
      "Attack · Packet loss on notifier",
      "Prometheus query",
      "Restart · tasks",
      "Diagnosis 1 · Packet loss on tasks",
      "Diagnosis 2 · Network latency on tasks",
      "Round finished · No correct diagnosis in time",
    ]);
  });

  it("names the attack by its fault and its target", () => {
    expect(
      stepTitle(attackStep(4, { kind: "cpu_stress", target: "gateway" })),
    ).toBe("Attack · CPU saturated on gateway");
  });

  it("calls an attack it cannot read an attack", () => {
    const step = { ...attackStep(4), attack: { kind: "", target: null } };

    expect(stepTitle(step as never)).toBe("Attack");
  });

  it.each<[string, Record<string, string | number>, string]>([
    ["promql", { query: "up" }, "Prometheus query"],
    ["pods", { service: "notifier" }, "Pods · notifier"],
    ["pods", {}, "Pods"],
    ["logs", { service: "tasks", lines: 50 }, "Logs · tasks"],
    ["events", { service: "gateway" }, "Events · gateway"],
    ["events", {}, "Events"],
    [
      "describe",
      { kind: "pod", name: "tasks-7d9f" },
      "Description · pod tasks-7d9f",
    ],
    ["describe", { name: "tasks-7d9f" }, "Description · tasks-7d9f"],
    ["describe", {}, "Description"],
    ["rollout_history", { service: "tasks" }, "Rollout history · tasks"],
    ["restart", { service: "tasks" }, "Restart · tasks"],
    ["scale", { service: "tasks", replicas: 3 }, "Scale · tasks"],
    ["rollback", { service: "notifier" }, "Rollback · notifier"],
    [
      "set_memory_limit",
      { service: "tasks", limit_mib: 256 },
      "Memory limit · tasks",
    ],
  ])("names %s %j as %s", (tool, args, title) => {
    expect(stepTitle(callStep(10, tool, args))).toBe(title);
  });

  it("names a diagnosis by its attempt and what was declared", () => {
    expect(
      stepTitle(
        declareStep(20, {
          outcome: "correct",
          attempt: 3,
          diagnosis: { service: "notifier", kind: "network_latency" },
        }),
      ),
    ).toBe("Diagnosis 3 · Network latency on notifier");
  });

  it("names a diagnosis that was not graded by what Blue sent", () => {
    const refused = {
      ...callStep(20, "declare", { service: "tasks", kind: "pod_kill" }),
      result: null,
    };

    expect(stepTitle(refused)).toBe("Diagnosis · Pod killed on tasks");
    expect(stepTitle(callStep(21, "declare", { service: "tasks" }))).toBe(
      "Diagnosis",
    );
  });

  it("names a tool that is not in the catalogue as unknown", () => {
    expect(stepTitle(callStep(10, "exec", { cmd: "id" }))).toBe(
      "Unknown tool · exec",
    );
  });

  it("leaves out a target it cannot read", () => {
    const junk = {
      ...callStep(10, "logs"),
      call: { ...callStep(10, "logs").call, args: [] },
    };

    expect(stepTitle(junk as never)).toBe("Logs");
    expect(stepTitle(callStep(10, "restart", { service: 7 }))).toBe("Restart");
    expect(stepTitle(callStep(10, "restart", { service: "  " }))).toBe(
      "Restart",
    );
  });

  it("prints values chosen by a model as plain text on one line", () => {
    expect(stepTitle(callStep(10, "restart", { service: "a\nb‮c" }))).toBe(
      "Restart · a\\nb\\u{202e}c",
    );
    expect(
      stepTitle(callStep(10, "restart", { service: "<b>tasks</b>" })),
    ).toBe("Restart · <b>tasks</b>");
    const long = stepTitle(callStep(10, "x".repeat(200)));
    expect(long.length).toBeLessThan(80);
    expect(long.endsWith("…")).toBe(true);
  });

  it.each<[RoundOutcome, string]>([
    ["recovered", "Round finished · Back to green"],
    ["open_timed_out", "Round finished · Target never calm"],
    ["attack_timed_out", "Round finished · No attack in time"],
    ["in_progress_timed_out", "Round finished · No correct diagnosis in time"],
    ["recovering_timed_out", "Round finished · SLOs stayed red"],
  ])("names the end of a round that ended %s", (outcome, title) => {
    expect(stepTitle(finishedStep(300, outcome))).toBe(title);
  });

  it("names an outcome it does not know from its own name", () => {
    const step = {
      ...finishedStep(300, "recovered"),
      outcome: "referee_stopped",
    };

    expect(stepTitle(step as never)).toBe("Round finished · referee stopped");
  });
});
