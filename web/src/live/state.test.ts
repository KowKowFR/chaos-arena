import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import type { LiveEvent } from "./contract.ts";
import {
  ROUND_7,
  ROUND_8,
  attack,
  clock,
  event,
  finished,
  opened,
  pricedUsage,
  round,
  score,
  slo,
  text,
  toolCall,
  toolResult,
  usage,
} from "./fixtures.ts";
import {
  MAX_GAPS,
  MAX_REASON_CHARS,
  MAX_RECENT_CALLS,
  MAX_ROUNDS,
  MAX_SLO_POINTS,
  MAX_TEXT_CHARS,
  MAX_TOOL_CALLS,
  applyEvents,
  emptyLiveData,
  type LiveData,
} from "./state.ts";

const CALL_1 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d21";
const CALL_2 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d22";

function apply(events: readonly LiveEvent[], data = emptyLiveData()): LiveData {
  return applyEvents(data, events);
}

function roundId(n: number): string {
  return `0193a0c2-7d1e-7b3a-9c4f-${String(n).padStart(12, "0")}`;
}

describe("the samples written by the Rust serializer", () => {
  const SAMPLE_ROUND = samples.RoundId[0];

  it("build the whole state of their round", () => {
    const data = apply(samples.Event);
    const live = data.rounds[SAMPLE_ROUND];

    expect(data.lastSeq).toBe(10);
    expect(data.roundOrder).toEqual([SAMPLE_ROUND]);
    expect(live).toMatchObject({
      id: SAMPLE_ROUND,
      tournamentId: samples.TournamentId[0],
      number: 7,
      openedAt: "2026-12-07T14:45:00Z",
      finishedAt: "2026-12-07T14:55:00.250Z",
      winner: "red",
      phase: "finished",
      score: { red: 135, blue: -10 },
      attackedAt: "2026-12-07T14:45:08.250Z",
      incomplete: false,
    });
    expect(live.phases).toEqual([
      { phase: "open", at: "2026-12-07T14:45:00Z" },
      { phase: "recovering", at: "2026-12-07T14:45:08.250Z" },
      { phase: "finished", at: "2026-12-07T14:55:00.250Z" },
    ]);
    expect(live.agents.blue.text).toBe(
      "The p95 is above 300 ms. Which service is slow?",
    );
    expect(live.agents.blue.model).toBe("claude-opus-5-5");
    expect(live.agents.blue.usage).toEqual({
      calls: 1,
      inputTokens: 3120,
      outputTokens: 240,
      cacheCreationInputTokens: 0,
      cacheReadInputTokens: 1800,
      durationMs: 2150,
      costMicroUsd: 17640,
    });
    expect(live.agents.blue.tools).toEqual([
      {
        seq: 5,
        at: "2026-12-07T14:45:08.250Z",
        call: samples.ToolCall[0],
        result: samples.ToolResult[0],
        resultAt: "2026-12-07T14:45:08.250Z",
        reason: "The p95 is above 300 ms. Which service is slow?",
        spentMicroUsd: 0,
        scoreDelta: null,
      },
    ]);
    expect(live.agents.blue.toolCounts).toEqual({ allowed: 1, refused: 0 });
    expect(live.agents.red.text).toBe("");
    expect(live.slo).toEqual([
      {
        seq: 8,
        at: "2026-12-07T14:45:08.250Z",
        t: Date.UTC(2026, 11, 7, 14, 45, 8, 250),
        sample: samples.SloSample[0],
      },
    ]);
    expect(data.tournament).toEqual({
      id: samples.TournamentId[0],
      score: { red: 427, blue: 598 },
    });
    expect(data.sealedAttacks[SAMPLE_ROUND]).toEqual(samples.Attack[0]);
    expect(data.recentCalls).toEqual([
      {
        seq: 7,
        at: "2026-12-07T14:45:08.250Z",
        usage: samples.LlmUsage[0],
      },
    ]);
    expect(data.gaps).toEqual([]);
  });

  it("survive a trip through JSON, as on the wire", () => {
    const wire = samples.Event.map(
      (sample) => JSON.parse(JSON.stringify(sample)) as LiveEvent,
    );

    expect(apply(wire)).toEqual(apply(samples.Event));
  });
});

describe("order and duplicates", () => {
  it("assembles the reasoning of each side from its deltas, in order", () => {
    const data = apply([
      opened(1),
      text(2, "blue", "The p95 "),
      text(3, "red", "Choice "),
      text(4, "blue", "is above "),
      text(5, "red", "made."),
      text(6, "blue", "300 ms."),
    ]);

    expect(data.rounds[ROUND_7].agents.blue.text).toBe(
      "The p95 is above 300 ms.",
    );
    expect(data.rounds[ROUND_7].agents.red.text).toBe("Choice made.");
  });

  it("drops an event whose seq was already applied", () => {
    const events = [opened(1), text(2, "blue", "Once."), score(3, 20, 500)];
    const once = apply(events);

    const twice = apply(events, once);

    expect(twice.rounds).toBe(once.rounds);
    expect(twice.rounds[ROUND_7].agents.blue.text).toBe("Once.");
    expect(twice.duplicates).toBe(3);
    expect(twice.lastSeq).toBe(3);
  });

  it("takes only what is new from a replay that starts earlier", () => {
    const first = apply([
      opened(1),
      text(2, "blue", "a"),
      text(3, "blue", "b"),
    ]);

    const resumed = apply(
      [text(2, "blue", "a"), text(3, "blue", "b"), text(4, "blue", "c")],
      first,
    );

    expect(resumed.rounds[ROUND_7].agents.blue.text).toBe("abc");
    expect(resumed.duplicates).toBe(2);
    expect(resumed.gaps).toEqual([]);
  });

  it("drops an event that arrives after a later one", () => {
    const data = apply([
      opened(1),
      text(2, "blue", "a"),
      text(4, "blue", "c"),
      text(3, "blue", "b"),
    ]);

    expect(data.rounds[ROUND_7].agents.blue.text).toBe("ac");
    expect(data.lastSeq).toBe(4);
    expect(data.duplicates).toBe(1);
  });

  it("moves forward on a type it does not know, and changes nothing else", () => {
    const before = apply([opened(1)]);
    const unknown = {
      seq: 2,
      at: clock(2),
      round_id: ROUND_8,
      type: "round.paused",
      data: {},
    } as unknown as LiveEvent;

    const after = apply([unknown], before);

    expect(after.lastSeq).toBe(2);
    expect(after.roundOrder).toEqual([ROUND_7]);
    expect(after.rounds[ROUND_7]).toBe(before.rounds[ROUND_7]);
  });
});

describe("gaps", () => {
  it("records a hole in seq and flags the round it touches", () => {
    const data = apply([opened(1), text(2, "blue", "a"), text(6, "blue", "e")]);

    expect(data.gaps).toEqual([{ afterSeq: 2, beforeSeq: 6, at: clock(6) }]);
    expect(data.rounds[ROUND_7].incomplete).toBe(true);
    expect(data.rounds[ROUND_7].agents.blue.text).toBe("ae");
    expect(data.lastSeq).toBe(6);
  });

  it("flags the round that was played, not the one that opens after the hole", () => {
    const data = apply([
      opened(1),
      text(2, "blue", "a"),
      opened(9, ROUND_8, 8),
    ]);

    expect(data.rounds[ROUND_7].incomplete).toBe(true);
    expect(data.rounds[ROUND_8].incomplete).toBe(false);
  });

  it("flags a round joined after its opening", () => {
    const data = apply([
      text(40, "blue", "…the tasks service."),
      score(41, 5, 9),
    ]);

    expect(data.rounds[ROUND_7].incomplete).toBe(true);
    expect(data.rounds[ROUND_7].number).toBeNull();
    expect(data.rounds[ROUND_7].phase).toBeNull();
    expect(data.gaps).toEqual([]);
  });

  it("keeps the latest gaps only", () => {
    const events = Array.from({ length: MAX_GAPS + 5 }, (_, index) =>
      text(1 + index * 2, "blue", "x"),
    );

    const data = apply(events);

    expect(data.gaps).toHaveLength(MAX_GAPS);
    expect(data.gaps.at(-1)?.beforeSeq).toBe(1 + (MAX_GAPS + 4) * 2);
  });
});

describe("a history that restarts", () => {
  it("empties the state when a known seq carries something newer", () => {
    const old = apply([
      opened(1),
      text(2, "blue", "old"),
      attack(3),
      score(4, 20, 500),
    ]);

    const fresh = apply(
      [
        event(
          1,
          { type: "round.opened", data: round(ROUND_8, 1) },
          { roundId: ROUND_8, at: clock(600) },
        ),
        text(2, "blue", "new", { roundId: ROUND_8, at: clock(601) }),
      ],
      old,
    );

    expect(fresh.restarts).toBe(1);
    expect(fresh.roundOrder).toEqual([ROUND_8]);
    expect(fresh.rounds[ROUND_8].agents.blue.text).toBe("new");
    expect(fresh.rounds[ROUND_8].incomplete).toBe(false);
    expect(fresh.sealedAttacks).toEqual({});
    expect(fresh.tournament.score).toBeNull();
    expect(fresh.lastSeq).toBe(2);
    expect(fresh.gaps).toEqual([]);
  });

  it("does not take a replay for a restart", () => {
    // Persisted out of time order: seq 2 happened after seq 3.
    const events = [
      opened(1),
      text(2, "blue", "a", { at: clock(5) }),
      text(3, "blue", "b", { at: clock(4) }),
    ];

    const data = apply(events, apply(events));

    expect(data.restarts).toBe(0);
    expect(data.duplicates).toBe(3);
  });
});

describe("rounds", () => {
  it("keeps one state per round", () => {
    const first = apply([
      opened(1),
      text(2, "blue", "seven"),
      score(3, 20, 500),
      finished(4),
    ]);

    const both = apply(
      [
        opened(5, ROUND_8, 8),
        text(6, "blue", "eight", { roundId: ROUND_8 }),
        slo(7, 120, { roundId: ROUND_8 }),
      ],
      first,
    );

    expect(both.roundOrder).toEqual([ROUND_7, ROUND_8]);
    expect(both.rounds[ROUND_7]).toBe(first.rounds[ROUND_7]);
    expect(both.rounds[ROUND_7].agents.blue.text).toBe("seven");
    expect(both.rounds[ROUND_8].agents.blue.text).toBe("eight");
    expect(both.rounds[ROUND_8].number).toBe(8);
    expect(both.rounds[ROUND_8].slo).toHaveLength(1);
    expect(both.rounds[ROUND_7].slo).toHaveLength(0);
  });

  it("follows the phases with their times, each one once", () => {
    const data = apply([
      opened(1),
      event(2, { type: "round.phase", data: { phase: "attack" } }),
      event(3, { type: "round.phase", data: { phase: "in_progress" } }),
      event(4, { type: "round.phase", data: { phase: "recovering" } }),
      event(5, { type: "round.phase", data: { phase: "finished" } }),
      finished(6),
    ]);

    expect(data.rounds[ROUND_7].phase).toBe("finished");
    expect(data.rounds[ROUND_7].phases).toEqual([
      { phase: "open", at: clock(0) },
      { phase: "attack", at: clock(2) },
      { phase: "in_progress", at: clock(3) },
      { phase: "recovering", at: clock(4) },
      { phase: "finished", at: clock(5) },
    ]);
    expect(data.rounds[ROUND_7].finishedAt).toBe(clock(6));
    expect(data.rounds[ROUND_7].winner).toBe("red");
    expect(data.rounds[ROUND_7].score).toEqual({ red: 135, blue: -10 });
  });

  it("follows the scores of the round and of the tournament", () => {
    const data = apply([opened(1), score(2, 20, 500), score(3, 60, 540)]);

    expect(data.rounds[ROUND_7].score).toEqual({ red: 0, blue: 60 });
    expect(data.tournament.score).toEqual({ red: 400, blue: 540 });
  });

  it("forgets the total of another tournament", () => {
    const first = apply([opened(1), score(2, 20, 500)]);
    const other = round(ROUND_8, 1, {
      tournament_id: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9dff",
    });

    const next = apply(
      [event(3, { type: "round.opened", data: other }, { roundId: ROUND_8 })],
      first,
    );

    expect(next.tournament).toEqual({ id: other.tournament_id, score: null });
  });

  it("keeps the total seen before the tournament was named", () => {
    const data = apply([score(40, 20, 500), finished(41)]);

    expect(data.tournament.score).toEqual({ red: 400, blue: 500 });
  });

  it("keeps the most recent rounds and drops the others whole", () => {
    const events = Array.from({ length: MAX_ROUNDS + 2 }, (_, index) => [
      opened(index * 2 + 1, roundId(index), index + 1),
      attack(index * 2 + 2, { roundId: roundId(index) }),
    ]).flat();

    const data = apply(events);

    const kept = Array.from({ length: MAX_ROUNDS }, (_, index) =>
      roundId(index + 2),
    );
    expect(data.roundOrder).toEqual(kept);
    expect(Object.keys(data.rounds).sort()).toEqual(kept);
    expect(Object.keys(data.sealedAttacks).sort()).toEqual(kept);
  });
});

describe("tool calls", () => {
  it("lists the calls of a side in order, each with its result", () => {
    const data = apply([
      opened(1),
      toolCall(2, CALL_1),
      toolCall(3, CALL_2),
      toolResult(4, CALL_2, "second"),
      toolResult(5, CALL_1, "first"),
    ]);

    const { tools } = data.rounds[ROUND_7].agents.blue;
    expect(tools.map((entry) => [entry.seq, entry.result?.output])).toEqual([
      [2, "first"],
      [3, "second"],
    ]);
    expect(tools[0].resultAt).toBe(clock(5));
    expect(data.rounds[ROUND_7].agents.red.tools).toEqual([]);
  });

  it("counts refused calls apart and leaves them without a result", () => {
    const data = apply([
      opened(1),
      toolCall(2, CALL_1),
      toolCall(3, CALL_2, "blue", true),
      toolCall(4, "red-call", "red", true),
    ]);

    const { blue, red } = data.rounds[ROUND_7].agents;
    expect(blue.toolCounts).toEqual({ allowed: 1, refused: 1 });
    expect(blue.tools[1].result).toBeNull();
    expect(red.toolCounts).toEqual({ allowed: 0, refused: 1 });
    expect(red.tools).toHaveLength(1);
  });

  it("ignores a result whose call was never received", () => {
    const before = apply([opened(1), toolCall(2, CALL_1)]);

    const after = apply([toolResult(3, "unknown-call")], before);

    expect(after.rounds[ROUND_7]).toBe(before.rounds[ROUND_7]);
    expect(after.lastSeq).toBe(3);
  });

  it("records the diagnoses Blue declared, graded", () => {
    const graded = samples.GradedDiagnosis[1];
    const data = apply([
      opened(1),
      toolCall(2, CALL_1),
      event(3, {
        type: "tool.result",
        data: {
          call_id: CALL_1,
          output: "correct",
          is_error: false,
          diagnosis: graded,
        },
      }),
    ]);

    expect(data.rounds[ROUND_7].diagnoses).toEqual([
      { seq: 3, at: clock(3), callId: CALL_1, graded },
    ]);
  });
});

describe("what led to a tool call and what it caused", () => {
  it("keeps what the side wrote since its previous call as the reason of the next", () => {
    const data = apply([
      opened(1),
      text(2, "blue", "\nThe p95 is high. "),
      text(3, "red", "Red thinks."),
      text(4, "blue", "Which service?\n"),
      toolCall(5, CALL_1),
      toolCall(6, CALL_2),
      text(7, "blue", "tasks waits for notifier."),
    ]);

    const { blue, red } = data.rounds[ROUND_7].agents;
    expect(blue.tools.map((entry) => entry.reason)).toEqual([
      "The p95 is high. Which service?",
      "",
    ]);
    expect(blue.sinceCall).toBe("tasks waits for notifier.");
    expect(red.sinceCall).toBe("Red thinks.");
  });

  it("keeps the end of a long reason only", () => {
    const data = apply([
      opened(1),
      text(2, "blue", `${"a".repeat(MAX_REASON_CHARS)}end`),
      toolCall(3, CALL_1),
    ]);

    const [entry] = data.rounds[ROUND_7].agents.blue.tools;
    expect(entry.reason).toHaveLength(MAX_REASON_CHARS);
    expect(entry.reason.endsWith("end")).toBe(true);
  });

  it("charges each call with what the side's model calls cost since the previous one", () => {
    const data = apply([
      opened(1),
      pricedUsage(2, "blue", 1000),
      pricedUsage(3, "blue", 500),
      toolCall(4, CALL_1),
      toolCall(5, CALL_2),
      pricedUsage(6, "blue", 250),
    ]);

    const { blue } = data.rounds[ROUND_7].agents;
    expect(blue.tools.map((entry) => entry.spentMicroUsd)).toEqual([1500, 0]);
    expect(blue.costAtCall).toBe(1500);
  });

  it("puts a score change down to the call or result just before it", () => {
    const data = apply([
      opened(1),
      score(2, 0, 100),
      toolCall(3, CALL_1),
      score(4, 20, 120),
      toolResult(5, CALL_1),
      score(6, 30, 130),
      slo(7, 120),
      score(8, 35, 135),
    ]);

    const [entry] = data.rounds[ROUND_7].agents.blue.tools;
    expect(entry.scoreDelta).toEqual({ red: 0, blue: 30 });
    expect(data.rounds[ROUND_7].scoring).toBeNull();
    expect(data.rounds[ROUND_7].score).toEqual({ red: 0, blue: 35 });
  });

  it("leaves a call without a score change when the score did not move", () => {
    const data = apply([opened(1), toolCall(2, CALL_1), score(3, 0, 100)]);

    expect(data.rounds[ROUND_7].agents.blue.tools[0].scoreDelta).toBeNull();
  });
});

describe("usage", () => {
  it("adds up the calls of each side", () => {
    const data = apply([
      opened(1),
      usage(2, "blue"),
      usage(3, "red"),
      usage(4, "blue"),
    ]);

    const { blue, red } = data.rounds[ROUND_7].agents;
    expect(blue.usage).toEqual({
      calls: 2,
      inputTokens: 2000,
      outputTokens: 200,
      cacheCreationInputTokens: 20,
      cacheReadInputTokens: 1000,
      durationMs: 4000,
      costMicroUsd: 10000,
    });
    expect(red.usage.calls).toBe(1);
    expect(blue.model).toBe("claude-blue");
    expect(red.model).toBe("claude-red");
  });

  it("accounts a late report to the round the call was made for", () => {
    const data = apply([
      opened(1),
      finished(2),
      opened(3, ROUND_8, 8),
      usage(4, "blue", ROUND_7, { roundId: ROUND_8 }),
    ]);

    expect(data.rounds[ROUND_7].agents.blue.usage.calls).toBe(1);
    expect(data.rounds[ROUND_8].agents.blue.usage.calls).toBe(0);
    expect(data.roundOrder).toEqual([ROUND_7, ROUND_8]);
  });

  it("keeps the latest calls across rounds", () => {
    const events = [
      opened(1),
      ...Array.from({ length: MAX_RECENT_CALLS + 10 }, (_, index) =>
        usage(index + 2, "blue"),
      ),
    ];

    const data = apply(events);

    expect(data.recentCalls).toHaveLength(MAX_RECENT_CALLS);
    expect(data.recentCalls[0].seq).toBe(12);
    expect(data.recentCalls.at(-1)?.seq).toBe(MAX_RECENT_CALLS + 11);
    expect(data.rounds[ROUND_7].agents.blue.usage.calls).toBe(
      MAX_RECENT_CALLS + 10,
    );
  });
});

describe("limits", () => {
  it("bounds the SLO series to its latest points", () => {
    const events = [
      opened(1),
      ...Array.from({ length: MAX_SLO_POINTS + 25 }, (_, index) =>
        slo(index + 2, 100 + index),
      ),
    ];

    const { slo: series } = apply(events).rounds[ROUND_7];

    expect(series).toHaveLength(MAX_SLO_POINTS);
    expect(series[0].seq).toBe(27);
    expect(series.at(-1)?.sample.gateway_latency_p95_ms).toBe(
      100 + MAX_SLO_POINTS + 24,
    );
    expect(series.at(-1)?.t).toBe(Date.parse(clock(MAX_SLO_POINTS + 26)));
  });

  it("bounds the tool calls of a side and still counts them all", () => {
    const events = [
      opened(1),
      ...Array.from({ length: MAX_TOOL_CALLS + 3 }, (_, index) =>
        toolCall(index + 2, `call-${index}`),
      ),
    ];

    const { blue } = apply(events).rounds[ROUND_7].agents;

    expect(blue.tools).toHaveLength(MAX_TOOL_CALLS);
    expect(blue.tools[0].call.id).toBe("call-3");
    expect(blue.toolCounts.allowed).toBe(MAX_TOOL_CALLS + 3);
  });

  it("bounds the reasoning to its end", () => {
    const chunk = "x".repeat(MAX_TEXT_CHARS / 4);
    const events = [
      opened(1),
      ...Array.from({ length: 5 }, (_, index) =>
        text(index + 2, "blue", chunk),
      ),
      text(7, "blue", "the end"),
    ];

    const { text: reasoning } = apply(events).rounds[ROUND_7].agents.blue;

    expect(reasoning.length).toBeLessThanOrEqual(MAX_TEXT_CHARS);
    expect(reasoning.length).toBeGreaterThanOrEqual(MAX_TEXT_CHARS / 2);
    expect(reasoning.endsWith("the end")).toBe(true);
  });
});

describe("what an event leaves untouched", () => {
  it("keeps the identity of everything a text delta does not change", () => {
    const before = apply([
      opened(1),
      toolCall(2, CALL_1),
      slo(3, 120),
      text(4, "red", "Choice made."),
      usage(5, "blue"),
      opened(6, ROUND_8, 8),
    ]);

    const after = apply([text(7, "blue", "More.")], before);

    const was = before.rounds[ROUND_7];
    const now = after.rounds[ROUND_7];
    expect(now).not.toBe(was);
    expect(now.agents.blue).not.toBe(was.agents.blue);
    expect(now.agents.red).toBe(was.agents.red);
    expect(now.agents.blue.tools).toBe(was.agents.blue.tools);
    expect(now.agents.blue.usage).toBe(was.agents.blue.usage);
    expect(now.slo).toBe(was.slo);
    expect(now.phases).toBe(was.phases);
    expect(after.rounds[ROUND_8]).toBe(before.rounds[ROUND_8]);
    expect(after.roundOrder).toBe(before.roundOrder);
    expect(after.tournament).toBe(before.tournament);
    expect(after.recentCalls).toBe(before.recentCalls);
    expect(after.gaps).toBe(before.gaps);
    expect(after.sealedAttacks).toBe(before.sealedAttacks);
  });

  it("does not change the state it was given", () => {
    const before = apply([opened(1), text(2, "blue", "a")]);
    const snapshot = structuredClone(before);

    apply([text(3, "blue", "b"), slo(4, 120), toolCall(5, CALL_1)], before);

    expect(before).toEqual(snapshot);
  });
});
