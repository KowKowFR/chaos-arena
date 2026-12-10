import { describe, expect, it } from "vitest";
import type {
  BluePlayer,
  DiagnosisOutcome,
  RedPlayer,
  RoundSummary,
  Side,
} from "../../types/index.ts";
import { matchup, results, round } from "./fixtures.ts";
import {
  FALLBACK_PREFIX,
  attackRanking,
  champion,
  defenceRanking,
  duels,
  median,
  overallRanking,
  podium,
  specialities,
} from "./standings.ts";

const ai = (model: string) =>
  ({ kind: "ai", model, connection: "api_credits" }) as const;
const OPUS = "claude-opus-5-5";
const HAIKU = "claude-haiku-5-5";
const SONNET = "claude-sonnet-5-5";

let next = 0;

/** A finished round: who played, who won, and what Blue did. */
function played(
  red: RedPlayer,
  blue: BluePlayer,
  winner: Side,
  {
    fallback = false,
    detection = 20_000,
    recovery = 50_000,
    diagnoses = winner === "blue" ? ["correct"] : ["wrong"],
    useless = 0,
    redCost = 0,
    blueCost = 0,
  }: {
    fallback?: boolean;
    detection?: number | null;
    recovery?: number | null;
    diagnoses?: DiagnosisOutcome[];
    useless?: number;
    redCost?: number;
    blueCost?: number;
  } = {},
): RoundSummary {
  next += 1;
  const base = round("t", next, winner);
  const usage = (cost: number) => ({
    ...base.usage.total,
    cost_micro_usd: cost,
  });
  return {
    ...base,
    round: { ...base.round, id: `round-${next}` },
    attack: {
      kind: "pod_kill",
      target: "tasks",
      intensity: null,
      justification: fallback ? `${FALLBACK_PREFIX} drawn at random.` : "Mine.",
    },
    detection_ms: detection,
    recovery_ms: winner === "blue" ? recovery : null,
    diagnoses: diagnoses.map((outcome, index) => ({
      diagnosis: { service: "tasks", kind: "pod_kill" },
      outcome,
      attempt: index + 1,
      attempts_left: 2 - index,
    })),
    useless_actions: useless,
    usage: { red: usage(redCost), blue: usage(blueCost), total: usage(0) },
    players: { red, blue },
  };
}

function series(...rounds: RoundSummary[]) {
  return results("a", [
    matchup({ id: "a", red: ai(OPUS), blue: ai(HAIKU), rounds }),
  ]);
}

describe("median", () => {
  it("is the middle value, or the mean of the two middle ones", () => {
    expect(median([])).toBeNull();
    expect(median([3, 1, 2])).toBe(2);
    expect(median([4, 1, 3, 2])).toBe(2.5);
  });
});

describe("duels", () => {
  it("counts the rounds each model won, attacking or defending", () => {
    const all = duels(
      series(
        played(ai(OPUS), ai(HAIKU), "blue"), // Haiku defends and wins
        played(ai(HAIKU), ai(OPUS), "blue"), // Opus
        played(ai(OPUS), ai(HAIKU), "red"), // Opus
        played(ai(HAIKU), ai(OPUS), "blue"), // Opus
      ),
    );

    expect(all).toHaveLength(1);
    expect(all[0]).toMatchObject({
      models: [OPUS, HAIKU],
      wins: [3, 1],
      winner: OPUS,
    });
    expect(all[0]?.rounds.map((r) => [r.attacker, r.winner])).toEqual([
      [0, 1],
      [1, 0],
      [0, 0],
      [1, 0],
    ]);
  });

  it("is a draw when both won as many rounds", () => {
    const [duel] = duels(
      series(
        played(ai(OPUS), ai(HAIKU), "blue"),
        played(ai(HAIKU), ai(OPUS), "blue"),
      ),
    );
    expect(duel?.winner).toBeNull();
  });

  it("leaves out the baselines, a model against itself and stopped rounds", () => {
    const stopped = played(ai(OPUS), ai(HAIKU), "blue");
    stopped.round = { ...stopped.round, winner: null };
    expect(
      duels(
        series(
          played({ kind: "random", seed: 1 }, ai(OPUS), "blue"),
          played(ai(OPUS), { kind: "runbook" }, "red"),
          played(ai(OPUS), ai(OPUS), "red"),
          stopped,
        ),
      ),
    ).toEqual([]);
  });

  it("counts a round once when it is in two matchups of the results", () => {
    const one = played(ai(OPUS), ai(HAIKU), "red");
    const twice = results("a", [
      matchup({ id: "a", red: ai(OPUS), blue: ai(HAIKU), rounds: [one] }),
      matchup({ id: "b", red: ai(OPUS), blue: ai(HAIKU), rounds: [one] }),
    ]);
    expect(duels(twice)[0]?.wins).toEqual([1, 0]);
  });
});

describe("champion", () => {
  it("is the model with the most duels won, then the most rounds", () => {
    const all = duels(
      series(
        played(ai(OPUS), ai(HAIKU), "red"),
        played(ai(OPUS), ai(SONNET), "red"),
        played(ai(SONNET), ai(HAIKU), "red"),
      ),
    );
    expect(champion(all)).toBe(OPUS);
  });

  it("is nobody without a duel, or when the first two are even", () => {
    expect(champion([])).toBeNull();
    const even = duels(
      series(
        played(ai(OPUS), ai(HAIKU), "red"),
        played(ai(HAIKU), ai(OPUS), "red"),
      ),
    );
    expect(champion(even)).toBeNull();
  });
});

describe("attackRanking", () => {
  it("ranks by rounds won with an attack of one's own", () => {
    const lines = attackRanking(
      series(
        played(ai(OPUS), ai(HAIKU), "red", { fallback: true, redCost: 90 }),
        played(ai(OPUS), ai(HAIKU), "blue", { fallback: true, redCost: 90 }),
        played(ai(HAIKU), ai(OPUS), "red", { redCost: 2 }),
        played(ai(HAIKU), ai(OPUS), "blue", {
          diagnoses: ["wrong", "partial", "correct"],
          redCost: 2,
        }),
        played({ kind: "random", seed: 42 }, ai(OPUS), "red", {
          fallback: true,
        }),
        played({ kind: "random", seed: 42 }, ai(OPUS), "blue"),
      ),
    );

    expect(
      lines.map((line) => [line.rank, line.key, line.won, line.chosen]),
    ).toEqual([
      [1, HAIKU, 1, 2],
      [2, "random", 1, 2],
      [3, OPUS, 0, 0],
    ]);
    expect(lines[0]).toMatchObject({
      played: 2,
      winRate: 0.5,
      mistakesPerRound: 1.5,
      costPerRoundMicroUsd: 2,
      baseline: false,
    });
    expect(lines[1]?.baseline).toBe(true);
  });
});

describe("defenceRanking", () => {
  it("ranks by rounds won, then fewer mistakes, then faster detection", () => {
    const lines = defenceRanking(
      series(
        played(ai(HAIKU), ai(OPUS), "blue", {
          detection: 10_000,
          blueCost: 60,
        }),
        played(ai(HAIKU), ai(OPUS), "blue", {
          detection: 30_000,
          blueCost: 60,
        }),
        played(ai(OPUS), ai(HAIKU), "blue", {
          diagnoses: ["partial", "correct"],
          blueCost: 6,
        }),
        played(ai(OPUS), ai(HAIKU), "blue", { blueCost: 6, useless: 1 }),
        played(ai(OPUS), { kind: "runbook" }, "red", { detection: null }),
      ),
    );

    expect(lines.map((line) => [line.rank, line.key])).toEqual([
      [1, OPUS],
      [2, HAIKU],
      [3, "runbook"],
    ]);
    expect(lines[0]).toMatchObject({
      won: 2,
      winRate: 1,
      detectionMedianMs: 20_000,
      recoveryMedianMs: 50_000,
      mistakes: 0,
      costPerWinMicroUsd: 60,
    });
    expect(lines[1]).toMatchObject({ mistakes: 1, uselessActions: 1 });
    expect(lines[2]).toMatchObject({
      won: 0,
      detectionMedianMs: null,
      recoveryMedianMs: null,
      costPerWinMicroUsd: null,
      baseline: true,
    });
  });
});

describe("specialities", () => {
  it("names the best of each side on each fault kind and service", () => {
    const opusFast = { detection: 5_000 };
    const latency = (r: RoundSummary) => ({
      ...r,
      attack: {
        ...r.attack!,
        kind: "network_latency" as const,
        target: "notifier" as const,
      },
    });
    const { byFault, byService } = specialities(
      series(
        // Overall, Opus defends best (3/3); Haiku only on latency.
        played(ai(HAIKU), ai(OPUS), "blue", opusFast),
        played(ai(HAIKU), ai(OPUS), "blue", opusFast),
        latency(played(ai(HAIKU), ai(OPUS), "blue", { detection: 30_000 })),
        latency(played(ai(OPUS), ai(HAIKU), "blue", { detection: 9_000 })),
        played(ai(OPUS), ai(HAIKU), "red"),
        played(ai(OPUS), ai(HAIKU), "red", { fallback: true }),
      ),
    );

    expect(byFault.map((row) => row.key)).toEqual([
      "pod_kill",
      "network_latency",
    ]);
    const pod = byFault[0];
    expect(pod?.defence).toMatchObject({ key: OPUS, won: 2, played: 2 });
    expect(pod?.defence?.specialist).toBe(false);
    expect(pod?.attack).toMatchObject({ key: OPUS, won: 1, played: 2 });
    // Haiku won no latency round as Red, Opus did not attack there.
    expect(byFault[1]?.attack).toBeNull();

    const lat = byFault[1];
    expect(lat?.defence).toMatchObject({
      key: HAIKU,
      detectionMedianMs: 9_000,
      tied: false,
      specialist: true,
    });

    expect(byService.map((row) => row.key)).toEqual(["tasks", "notifier"]);
  });

  it("is empty without a counted round", () => {
    expect(specialities(series())).toEqual({ byFault: [], byService: [] });
  });
});

describe("overallRanking", () => {
  it("ranks every model by the share of rounds won, on either side", () => {
    const ranking = overallRanking(
      series(
        played(ai(OPUS), ai(HAIKU), "red"),
        played(ai(HAIKU), ai(OPUS), "blue"),
        played(ai(OPUS), ai(SONNET), "blue"),
        played(ai(SONNET), { kind: "runbook" }, "red"),
      ),
    );

    expect(
      ranking.map(({ key, rank, won, played, wonAttacking, wonDefending }) => ({
        key,
        rank,
        won,
        played,
        wonAttacking,
        wonDefending,
      })),
    ).toEqual([
      {
        key: SONNET,
        rank: 1,
        won: 2,
        played: 2,
        wonAttacking: 1,
        wonDefending: 1,
      },
      {
        key: OPUS,
        rank: 2,
        won: 2,
        played: 3,
        wonAttacking: 1,
        wonDefending: 1,
      },
      {
        key: HAIKU,
        rank: 3,
        won: 0,
        played: 2,
        wonAttacking: 0,
        wonDefending: 0,
      },
      {
        key: "runbook",
        rank: 3,
        won: 0,
        played: 1,
        wonAttacking: 0,
        wonDefending: 0,
      },
    ]);
  });

  it("puts on the podium the first three places, ties included", () => {
    const lines = [1, 2, 2, 4].map((rank) => ({ rank }));
    expect(podium(lines)).toEqual([{ rank: 1 }, { rank: 2 }, { rank: 2 }]);
  });
});
