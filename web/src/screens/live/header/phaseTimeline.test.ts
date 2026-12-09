import { describe, expect, it } from "vitest";
import {
  ROUND_7,
  event,
  opened,
  toolCall,
  toolResult,
} from "../../../live/fixtures.ts";
import type { ToolCallLive } from "../../../live/index.ts";
import { applyEvents, emptyLiveData } from "../../../live/state.ts";
import type { Phase } from "../../../types/index.ts";
import {
  SEGMENTS,
  repairStarted,
  timelineStates,
  type SegmentState,
} from "./phaseTimeline.ts";

/** One call by Blue, as the store keeps it. */
function call(tool: string, allowed = true): ToolCallLive {
  return {
    seq: 1,
    at: "2026-12-07T14:45:20Z",
    call: {
      id: `call-${tool}`,
      side: "blue",
      tool,
      args: {},
      verdict: allowed
        ? { status: "allowed" }
        : {
            status: "refused",
            reason: "action_limit_reached",
            message: "4 actions already made",
          },
    },
    result: null,
    resultAt: null,
    reason: "",
    spentMicroUsd: 0,
    scoreDelta: null,
  };
}

/** The timeline of a round as one word per segment, in order. */
function states(
  phase: Phase | null,
  entered: Phase[],
  options: { repair?: boolean; incomplete?: boolean } = {},
): SegmentState[] {
  return timelineStates({
    phase,
    entered,
    repairStarted: options.repair ?? false,
    incomplete: options.incomplete ?? false,
  });
}

describe("repairStarted", () => {
  it("is false before Blue has called anything", () => {
    expect(repairStarted([])).toBe(false);
  });

  it("stays false while Blue only observes", () => {
    const observations = [
      "promql",
      "pods",
      "logs",
      "events",
      "describe",
      "rollout_history",
    ].map((tool) => call(tool));

    expect(repairStarted(observations)).toBe(false);
  });

  it.each(["restart", "scale", "rollback", "set_memory_limit"])(
    "starts with Blue's first action: %s",
    (tool) => {
      expect(repairStarted([call("promql"), call(tool)])).toBe(true);
    },
  );

  it("starts with Blue's first declaration, whatever its grade", () => {
    expect(repairStarted([call("logs"), call("declare")])).toBe(true);
  });

  it("ignores a call the referee refused", () => {
    expect(
      repairStarted([call("restart", false), call("declare", false)]),
    ).toBe(false);
  });

  it("ignores a tool that does not exist", () => {
    expect(repairStarted([call("exec")])).toBe(false);
  });

  it("reads the calls as the live store keeps them", () => {
    const declare = event(5, {
      type: "tool.call",
      data: {
        id: "call-2",
        side: "blue",
        tool: "declare",
        args: { service: "tasks", kind: "network_latency" },
        verdict: { status: "allowed" },
      },
    });
    const observing = applyEvents(emptyLiveData(), [
      opened(1),
      toolCall(2, "call-1"),
      toolResult(3, "call-1"),
      // Red's calls are not Blue's.
      toolCall(4, "call-red", "red"),
    ]);
    const repairing = applyEvents(observing, [declare]);

    expect(repairStarted(observing.rounds[ROUND_7].agents.blue.tools)).toBe(
      false,
    );
    expect(repairStarted(repairing.rounds[ROUND_7].agents.blue.tools)).toBe(
      true,
    );
  });
});

describe("timelineStates", () => {
  it("has six segments", () => {
    expect(SEGMENTS).toEqual([
      "calm",
      "attack",
      "detection",
      "repair",
      "recovery",
      "reveal",
    ]);
  });

  it("is all still to come while there is no round", () => {
    expect(states(null, [])).toEqual(Array(6).fill("upcoming"));
  });

  it.each<[Phase, boolean, SegmentState[]]>([
    [
      "open",
      false,
      ["current", "upcoming", "upcoming", "upcoming", "upcoming", "upcoming"],
    ],
    [
      "attack",
      false,
      ["done", "current", "upcoming", "upcoming", "upcoming", "upcoming"],
    ],
    [
      "in_progress",
      false,
      ["done", "done", "current", "upcoming", "upcoming", "upcoming"],
    ],
    [
      "in_progress",
      true,
      ["done", "done", "done", "current", "upcoming", "upcoming"],
    ],
    [
      "recovering",
      true,
      ["done", "done", "done", "done", "current", "upcoming"],
    ],
  ])(
    "follows the round in %s (repair started: %s)",
    (phase, repair, expected) => {
      expect(states(phase, [], { repair })).toEqual(expected);
    },
  );

  it("splits in_progress into Detection and Repair on the repair rule alone", () => {
    const entered: Phase[] = ["open", "attack", "in_progress"];

    expect(states("in_progress", entered)[2]).toBe("current");
    expect(states("in_progress", entered, { repair: true })[3]).toBe("current");
  });

  it("does not need the earlier phases to have been received", () => {
    // Joined while the round was recovering: what came before happened.
    expect(states("recovering", ["recovering"], { incomplete: true })).toEqual([
      "done",
      "done",
      "done",
      "done",
      "current",
      "upcoming",
    ]);
  });

  it("ends on Reveal with everything done after a full round", () => {
    expect(
      states(
        "finished",
        ["open", "attack", "in_progress", "recovering", "finished"],
        { repair: true },
      ),
    ).toEqual(["done", "done", "done", "done", "done", "current"]);
  });

  it.each<[string, Phase[], boolean, SegmentState[]]>([
    [
      "open",
      ["open", "finished"],
      false,
      ["done", "skipped", "skipped", "skipped", "skipped", "current"],
    ],
    [
      "attack",
      ["open", "attack", "finished"],
      false,
      ["done", "done", "skipped", "skipped", "skipped", "current"],
    ],
    [
      "in_progress, Blue still observing",
      ["open", "attack", "in_progress", "finished"],
      false,
      ["done", "done", "done", "skipped", "skipped", "current"],
    ],
    [
      "in_progress, Blue repairing",
      ["open", "attack", "in_progress", "finished"],
      true,
      ["done", "done", "done", "done", "skipped", "current"],
    ],
    [
      "recovering",
      ["open", "attack", "in_progress", "recovering", "finished"],
      true,
      ["done", "done", "done", "done", "done", "current"],
    ],
  ])(
    "marks what a timeout in %s skipped",
    (_phase, entered, repair, expected) => {
      expect(states("finished", entered, { repair })).toEqual(expected);
    },
  );

  it("counts Repair as done once the round recovered, even without the call", () => {
    expect(
      states("finished", ["open", "attack", "in_progress", "recovering"]),
    ).toEqual(["done", "done", "done", "done", "done", "current"]);
  });

  it("does not call skipped what it did not receive", () => {
    // Only the end of the round was received.
    expect(states("finished", ["finished"], { incomplete: true })).toEqual([
      "unknown",
      "unknown",
      "unknown",
      "unknown",
      "unknown",
      "current",
    ]);
    // Joined during the attack, then the round timed out.
    expect(
      states("finished", ["attack", "finished"], { incomplete: true }),
    ).toEqual(["done", "done", "unknown", "unknown", "unknown", "current"]);
  });
});
