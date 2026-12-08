import { describe, expect, it } from "vitest";
import {
  IDS,
  SAMPLE_AI,
  SAMPLE_RUNBOOK,
  finishedSampleResults,
  matchup,
  players,
  results,
  round,
  sampleResults,
  stats,
} from "./fixtures.ts";
import { formatParts, kpisOf, type Kpi, type KpiPart } from "./kpis.ts";
import { matchupTabs, type MatchupTab } from "./matchups.ts";

/** The cards as they read once counted: label, value, sub line. */
function cards(kpis: readonly Kpi[]) {
  return kpis.map((kpi) => [kpi.label, formatParts(kpi.parts), kpi.sub]);
}

function tabOf(tabs: MatchupTab[], id: string): MatchupTab {
  const tab = tabs.find((candidate) => candidate.id === id);
  if (tab === undefined) {
    throw new Error(`no tab for ${id}`);
  }
  return tab;
}

describe("a tab alone: score, detection, MTTR, diagnoses", () => {
  it("reads the matchup of the tab", () => {
    const tab = tabOf(matchupTabs(sampleResults), SAMPLE_AI);

    expect(cards(kpisOf(tab))).toEqual([
      ["Score so far", "Blue 170 · Red 160", "1 of 2 rounds for Blue"],
      ["Median detection", "28 s", "after the attack started"],
      ["Median MTTR", "48 s", "until back to green"],
      ["Correct diagnoses", "50%", "1 of 2 rounds · 3 attempts maximum"],
    ]);
  });

  it("calls the score final once the matchup is over", () => {
    const tab = tabOf(matchupTabs(finishedSampleResults), SAMPLE_AI);

    expect(kpisOf(tab)[0]?.label).toBe("Final score");
  });

  it("shows dashes, never zeros, before any round is counted", () => {
    const fresh = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      status: "running",
    });
    const [tab] = matchupTabs(results(IDS.ai, [fresh]));
    if (tab === undefined) {
      throw new Error("one tab");
    }

    expect(cards(kpisOf(tab))).toEqual([
      ["Score so far", "Blue 0 · Red 0", "no round finished yet"],
      ["Median detection", "–", "no finished round to measure yet"],
      ["Median MTTR", "–", "no finished round to measure yet"],
      ["Correct diagnoses", "–", "no finished round to measure yet"],
    ]);
  });

  it("says why a median is missing when rounds were counted", () => {
    const missed = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      byFault: { packet_loss: stats(0, 3, { diagnosed: 0 }) },
      roundsWon: { red: 3, blue: 0, none: 0 },
      score: { red: 420, blue: -15 },
    });
    const [tab] = matchupTabs(results(IDS.ai, [missed]));
    if (tab === undefined) {
      throw new Error("one tab");
    }

    expect(cards(kpisOf(tab))).toEqual([
      ["Final score", "Blue -15 · Red 420", "0 of 3 rounds for Blue"],
      ["Median detection", "–", "no fault detected"],
      ["Median MTTR", "–", "no round resolved"],
      ["Correct diagnoses", "0%", "0 of 3 rounds · 3 attempts maximum"],
    ]);
  });
});

describe("Blue AI vs runbook: resolved, detection, network faults, useless actions", () => {
  it("puts the AI first and the script second", () => {
    const tab = tabOf(matchupTabs(sampleResults), SAMPLE_RUNBOOK);

    expect(cards(kpisOf(tab))).toEqual([
      ["Resolved rounds", "AI 50% · script 50%", "out of 2 rounds each"],
      [
        "Median detection",
        "AI 28 s · script 12 s",
        "the script detects faster",
      ],
      [
        "Network faults resolved",
        "AI 0% · script –",
        "latency, packet loss, error responses",
      ],
      ["Useless actions", "AI 1 · script 0", "over the finished rounds"],
    ]);
  });

  it("adds up the network faults and compares the medians", () => {
    const ai = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      byFault: {
        network_latency: stats(2, 3),
        packet_loss: stats(3, 4),
        http_error: stats(1, 1),
        pod_kill: stats(0, 9),
      },
      overall: { detection_median_ms: 9_000, useless_actions: 4 },
    });
    const runbook = matchup({
      id: IDS.runbook,
      red: players.redAi,
      blue: players.runbook,
      byFault: { network_latency: stats(0, 2), pod_kill: stats(5, 5) },
      overall: { detection_median_ms: 12_000 },
    });
    const tab = tabOf(matchupTabs(results(IDS.ai, [ai, runbook])), IDS.runbook);

    expect(cards(kpisOf(tab))).toEqual([
      ["Resolved rounds", "AI 35% · script 71%", "out of 17 and 7 rounds"],
      ["Median detection", "AI 9 s · script 12 s", "the AI detects faster"],
      [
        "Network faults resolved",
        "AI 75% · script 0%",
        "latency, packet loss, error responses",
      ],
      ["Useless actions", "AI 4 · script 0", "over the finished rounds"],
    ]);
  });

  it("says when the medians are equal or one is missing", () => {
    const same = (ms: number | null) =>
      matchupTabs(
        results(IDS.ai, [
          matchup({
            id: IDS.ai,
            red: players.redAi,
            blue: players.blueAi,
            overall: { detection_median_ms: 12_000 },
          }),
          matchup({
            id: IDS.runbook,
            red: players.redAi,
            blue: players.runbook,
            overall: { detection_median_ms: ms },
          }),
        ]),
      );

    expect(kpisOf(tabOf(same(12_000), IDS.runbook))[1]?.sub).toBe(
      "the same median for both",
    );
    expect(kpisOf(tabOf(same(null), IDS.runbook))[1]?.sub).toBe(
      "after the attack started",
    );
    expect(kpisOf(tabOf(same(null), IDS.runbook))[0]?.sub).toBe(
      "no finished round to measure yet",
    );
  });
});

describe("Red AI vs random: points, undetected, favourite target, attacks without effect", () => {
  const ai = matchup({
    id: IDS.ai,
    red: players.redAi,
    blue: players.blueAi,
    byFault: {
      network_latency: stats(4, 11, { detected: 7 }),
      pod_kill: stats(9, 9, { detected: 9 }),
    },
    score: { red: 2780, blue: 3420 },
    red_: {
      attacks_by_target: { tasks: 11, notifier: 6, gateway: 3 },
      favourite_target: "tasks",
      ineffective_attacks: 1,
    },
    rounds: Array.from({ length: 20 }, (_, index) =>
      round(IDS.ai, index + 1, "blue"),
    ),
  });
  const random = matchup({
    id: IDS.random,
    red: players.random,
    blue: players.blueAi,
    byFault: { pod_kill: stats(18, 19, { detected: 18 }) },
    score: { red: 1960, blue: 3900 },
    red_: { ineffective_attacks: 5 },
    rounds: Array.from({ length: 19 }, (_, index) =>
      round(IDS.random, index + 1, "blue"),
    ),
  });

  it("puts Red AI first and random Red second", () => {
    const tab = tabOf(
      matchupTabs(results(IDS.random, [ai, random])),
      IDS.random,
    );

    expect(cards(kpisOf(tab))).toEqual([
      [
        "Points taken by Red",
        "AI 2,780 · random 1,960",
        "over 20 and 19 rounds",
      ],
      [
        "Undetected faults",
        "AI 4 · random 1",
        "not detected before the round ended",
      ],
      ["Red AI's favourite target", "tasks", "11 attacks of 20"],
      [
        "Attacks without effect",
        "AI 1 · random 5",
        "the fault did not degrade the target",
      ],
    ]);
  });

  it("has nothing to count the points over before a round is played", () => {
    const tab = tabOf(
      matchupTabs(
        results(IDS.random, [
          { ...ai, rounds: [] },
          { ...random, rounds: [] },
        ]),
      ),
      IDS.random,
    );

    expect(kpisOf(tab)[0]?.sub).toBe("no round played yet");
  });

  it("has no favourite target before any attack is counted", () => {
    const quiet = {
      ...ai,
      red: {
        attacks_by_target: {},
        favourite_target: null,
        ineffective_attacks: 0,
      },
    };
    const tab = tabOf(
      matchupTabs(results(IDS.random, [quiet, random])),
      IDS.random,
    );

    expect(cards(kpisOf(tab))[2]).toEqual([
      "Red AI's favourite target",
      "–",
      "no attack counted yet",
    ]);
  });
});

describe("formatParts", () => {
  const parts: KpiPart[] = [
    { side: "AI", figure: { type: "percent", value: 82 } },
    { side: "script", figure: { type: "percent", value: null } },
    { side: null, figure: { type: "duration", ms: 168_000 } },
    { side: null, figure: { type: "count", value: 3420 } },
    { side: null, figure: { type: "text", text: "tasks" } },
  ];

  it("writes every number at the share of the count-up", () => {
    expect(formatParts(parts, { progress: 0 })).toBe(
      "AI 0% · script – · 0 s · 0 · tasks",
    );
    expect(formatParts(parts, { progress: 0.5 })).toBe(
      "AI 41% · script – · 1 min 24 s · 1,710 · tasks",
    );
    expect(formatParts(parts)).toBe(
      "AI 82% · script – · 2 min 48 s · 3,420 · tasks",
    );
  });

  it("says a missing number in words for a screen reader", () => {
    expect(formatParts(parts, { spoken: true })).toBe(
      "AI 82% · script no value · 2 min 48 s · 3,420 · tasks",
    );
  });
});
