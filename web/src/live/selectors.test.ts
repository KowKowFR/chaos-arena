import { describe, expect, it } from "vitest";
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
  score,
  slo,
  text,
  toolCall,
  usage,
} from "./fixtures.ts";
import {
  selectAgent,
  selectAgentCost,
  selectAgentModel,
  selectAgentText,
  selectAgentUsage,
  selectAllowedToolCalls,
  selectAttackedAt,
  selectConnection,
  selectConnectionStatus,
  selectCurrentRoundId,
  selectDiagnoses,
  selectFinishedAt,
  selectGaps,
  selectIsIncomplete,
  selectLatestSlo,
  selectOpenedAt,
  selectPhase,
  selectPhases,
  selectRecentCalls,
  selectRefusedToolCalls,
  selectRevealedAttack,
  selectRound,
  selectRoundIds,
  selectRoundNumber,
  selectRoundScore,
  selectSlo,
  selectToolCalls,
  selectTournamentScore,
  selectWinner,
} from "./selectors.ts";
import { applyEvents } from "./state.ts";
import { initialLiveState, type LiveState } from "./store.ts";

function stateAfter(events: readonly LiveEvent[]): LiveState {
  const initial = initialLiveState();
  return { ...initial, ...applyEvents(initial, events) };
}

const ATTACK = {
  kind: "network_latency",
  target: "notifier",
  intensity: 600,
  justification: "Blue missed two network faults out of six.",
};

describe("Red's attack", () => {
  it("stays masked while the round is played", () => {
    const state = stateAfter([
      opened(1),
      event(2, { type: "round.phase", data: { phase: "attack" } }),
      attack(3),
      event(4, { type: "round.phase", data: { phase: "in_progress" } }),
      event(5, { type: "round.phase", data: { phase: "recovering" } }),
    ]);

    expect(selectRevealedAttack(ROUND_7)(state)).toBeNull();
    expect(selectAttackedAt(ROUND_7)(state)).toBe(attack(3).at);
  });

  it("is revealed by round.finished", () => {
    const state = stateAfter([opened(1), attack(2), finished(3)]);

    expect(selectRevealedAttack(ROUND_7)(state)).toEqual(ATTACK);
  });

  it("is revealed when the round enters the finished phase", () => {
    const state = stateAfter([
      opened(1),
      attack(2),
      event(3, { type: "round.phase", data: { phase: "finished" } }),
    ]);

    expect(selectRevealedAttack(ROUND_7)(state)).toEqual(ATTACK);
  });

  it("is not part of what the round selectors return", () => {
    const state = stateAfter([opened(1), attack(2), text(3, "red", "Done.")]);

    const visible = JSON.stringify([
      selectRound(ROUND_7)(state),
      selectAgent(ROUND_7, "red")(state),
    ]);

    expect(visible).not.toContain("network_latency");
    expect(visible).not.toContain("notifier");
    expect(visible).not.toContain("Blue missed");
  });

  it("is masked per round", () => {
    const state = stateAfter([
      opened(1),
      attack(2),
      finished(3),
      opened(4, ROUND_8, 8),
      attack(5, { roundId: ROUND_8 }),
    ]);

    expect(selectRevealedAttack(ROUND_7)(state)).toEqual(ATTACK);
    expect(selectRevealedAttack(ROUND_8)(state)).toBeNull();
  });

  it("is null for a finished round whose attack was never received", () => {
    const state = stateAfter([opened(1), finished(2)]);

    expect(selectRevealedAttack(ROUND_7)(state)).toBeNull();
  });
});

describe("selectors of a round", () => {
  const state = stateAfter([
    opened(1),
    text(2, "blue", "Which service is slow?"),
    toolCall(3, "call-1"),
    toolCall(4, "call-2", "blue", true),
    usage(5, "blue"),
    slo(6, 120),
    slo(7, 660),
    score(8, 20, 500),
    finished(9),
    opened(10, ROUND_8, 8),
  ]);

  it("read the header, the clock and the scores", () => {
    expect(selectRoundIds(state)).toEqual([ROUND_7, ROUND_8]);
    expect(selectCurrentRoundId(state)).toBe(ROUND_8);
    expect(selectRoundNumber(ROUND_7)(state)).toBe(7);
    expect(selectPhase(ROUND_7)(state)).toBe("finished");
    expect(selectPhase(ROUND_8)(state)).toBe("open");
    expect(selectPhases(ROUND_7)(state)).toHaveLength(2);
    expect(selectOpenedAt(ROUND_7)(state)).toBe(clock(0));
    expect(selectFinishedAt(ROUND_7)(state)).toBe(finished(9).at);
    expect(selectFinishedAt(ROUND_8)(state)).toBeNull();
    expect(selectRoundScore(ROUND_7)(state)).toEqual({ red: 135, blue: -10 });
    expect(selectWinner(ROUND_7)(state)).toBe("red");
    expect(selectTournamentScore(state)).toEqual({ red: 400, blue: 500 });
    expect(selectIsIncomplete(ROUND_7)(state)).toBe(false);
    expect(selectGaps(state)).toEqual([]);
  });

  it("read each side", () => {
    expect(selectAgentText(ROUND_7, "blue")(state)).toBe(
      "Which service is slow?",
    );
    expect(selectAgentText(ROUND_7, "red")(state)).toBe("");
    expect(selectAgentModel(ROUND_7, "blue")(state)).toBe("claude-blue");
    expect(selectAgentUsage(ROUND_7, "blue")(state)?.inputTokens).toBe(1000);
    expect(selectAgentCost(ROUND_7, "blue")(state)).toBe(5000);
    expect(selectToolCalls(ROUND_7, "blue")(state)).toHaveLength(2);
    expect(selectAllowedToolCalls(ROUND_7, "blue")(state)).toBe(1);
    expect(selectRefusedToolCalls(ROUND_7, "blue")(state)).toBe(1);
    expect(selectRecentCalls(state)).toHaveLength(1);
  });

  it("read the SLO series and its latest point", () => {
    expect(selectSlo(ROUND_7)(state)).toHaveLength(2);
    expect(selectLatestSlo(ROUND_7)(state)?.sample.gateway_latency_p95_ms).toBe(
      660,
    );
    expect(selectLatestSlo(ROUND_8)(state)).toBeNull();
  });

  it("return what the store holds, the same object on every call", () => {
    expect(selectRound(ROUND_7)(state)).toBe(state.rounds[ROUND_7]);
    expect(selectAgent(ROUND_7, "blue")(state)).toBe(
      state.rounds[ROUND_7].agents.blue,
    );
    expect(selectToolCalls(ROUND_7, "blue")(state)).toBe(
      selectToolCalls(ROUND_7, "blue")(state),
    );
    expect(selectLatestSlo(ROUND_7)(state)).toBe(state.rounds[ROUND_7].slo[1]);
  });

  it("answer with stable empty values for a round the store does not hold", () => {
    for (const id of [null, "unknown-round"]) {
      expect(selectRound(id)(state)).toBeNull();
      expect(selectRoundNumber(id)(state)).toBeNull();
      expect(selectPhase(id)(state)).toBeNull();
      expect(selectOpenedAt(id)(state)).toBeNull();
      expect(selectRoundScore(id)(state)).toBeNull();
      expect(selectWinner(id)(state)).toBeNull();
      expect(selectIsIncomplete(id)(state)).toBe(false);
      expect(selectAgent(id, "blue")(state)).toBeNull();
      expect(selectAgentText(id, "blue")(state)).toBe("");
      expect(selectAgentModel(id, "blue")(state)).toBeNull();
      expect(selectAgentUsage(id, "blue")(state)).toBeNull();
      expect(selectAgentCost(id, "blue")(state)).toBeNull();
      expect(selectAllowedToolCalls(id, "blue")(state)).toBe(0);
      expect(selectRefusedToolCalls(id, "blue")(state)).toBe(0);
      expect(selectLatestSlo(id)(state)).toBeNull();
      expect(selectAttackedAt(id)(state)).toBeNull();
      expect(selectRevealedAttack(id)(state)).toBeNull();

      expect(selectToolCalls(id, "blue")(state)).toEqual([]);
      expect(selectToolCalls(id, "blue")(state)).toBe(
        selectToolCalls(id, "red")(state),
      );
      expect(selectSlo(id)(state)).toBe(selectSlo(id)(state));
      expect(selectPhases(id)(state)).toBe(selectPhases(id)(state));
      expect(selectDiagnoses(id)(state)).toBe(selectDiagnoses(id)(state));
    }
  });
});

describe("selectAgentCost: what a side's calls cost in a round", () => {
  it("adds up the estimates of the side's calls, and nothing else", () => {
    const state = stateAfter([
      opened(1),
      pricedUsage(2, "red", 120_000),
      pricedUsage(3, "blue", 250_000),
      text(4, "blue", "Which service is slow?"),
      toolCall(5, "call-5"),
      pricedUsage(6, "blue", 170_000),
    ]);

    expect(selectAgentCost(ROUND_7, "red")(state)).toBe(120_000);
    expect(selectAgentCost(ROUND_7, "blue")(state)).toBe(420_000);
  });

  it("is zero for a side that made no call yet", () => {
    const state = stateAfter([opened(1), pricedUsage(2, "blue", 9000)]);

    expect(selectAgentCost(ROUND_7, "red")(state)).toBe(0);
  });

  it("starts from zero in the next round", () => {
    const state = stateAfter([
      opened(1),
      pricedUsage(2, "red", 120_000),
      pricedUsage(3, "blue", 420_000),
      finished(4),
      opened(5, ROUND_8, 8),
    ]);

    expect(selectCurrentRoundId(state)).toBe(ROUND_8);
    expect(selectAgentCost(ROUND_8, "red")(state)).toBe(0);
    expect(selectAgentCost(ROUND_8, "blue")(state)).toBe(0);
    // The round over keeps what it cost.
    expect(selectAgentCost(ROUND_7, "blue")(state)).toBe(420_000);
  });

  it("counts a late report in the round the call was made for", () => {
    const state = stateAfter([
      opened(1),
      finished(2),
      opened(3, ROUND_8, 8),
      pricedUsage(4, "blue", 30_000, ROUND_7, { roundId: ROUND_8 }),
      pricedUsage(5, "blue", 7000, ROUND_8),
    ]);

    expect(selectAgentCost(ROUND_8, "blue")(state)).toBe(7000);
    expect(selectAgentCost(ROUND_7, "blue")(state)).toBe(30_000);
  });

  it("counts a call once when the stream sends it again", () => {
    const call = pricedUsage(2, "blue", 30_000);

    const state = stateAfter([opened(1), call, call]);

    expect(selectAgentCost(ROUND_7, "blue")(state)).toBe(30_000);
  });
});

describe("selectors of the connection", () => {
  it("start closed, with no round", () => {
    const state = initialLiveState();

    expect(selectConnectionStatus(state)).toBe("closed");
    expect(selectConnection(state)).toEqual({
      status: "closed",
      failures: 0,
      retryAt: null,
    });
    expect(selectCurrentRoundId(state)).toBeNull();
    expect(selectTournamentScore(state)).toBeNull();
  });
});
