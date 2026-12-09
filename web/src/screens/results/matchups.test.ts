import { describe, expect, it } from "vitest";
import type { MatchupResults } from "../../types/index.ts";
import {
  IDS,
  SAMPLE_AI,
  SAMPLE_RUNBOOK,
  matchup,
  players,
  results,
  sampleResults,
  stats,
} from "./fixtures.ts";
import {
  faultRows,
  isRunning,
  matchupTabs,
  overviewOf,
  playersLabel,
  referenceOf,
  selectedTab,
  shapeOf,
  statusesOf,
  tabLabels,
  type MatchupTab,
} from "./matchups.ts";

const aiVsAi = matchup({
  id: IDS.ai,
  red: players.redAi,
  blue: players.blueAi,
});
const aiVsRunbook = matchup({
  id: IDS.runbook,
  red: players.redAi,
  blue: players.runbook,
});
const randomVsAi = matchup({
  id: IDS.random,
  red: players.random,
  blue: players.blueAi,
});
const randomVsRunbook = matchup({
  id: IDS.other,
  red: players.random,
  blue: players.runbook,
});
const evaluation = results(IDS.ai, [aiVsAi, aiVsRunbook, randomVsAi]);

function tabOf(tabs: MatchupTab[], id: string): MatchupTab {
  const tab = tabs.find((candidate) => candidate.id === id);
  if (tab === undefined) {
    throw new Error(`no tab for ${id}`);
  }
  return tab;
}

describe("shapeOf", () => {
  it("tells the three matchups of the evaluation from the rest", () => {
    expect(shapeOf(aiVsAi.tournament.config)).toBe("ai_vs_ai");
    expect(shapeOf(aiVsRunbook.tournament.config)).toBe("ai_vs_runbook");
    expect(shapeOf(randomVsAi.tournament.config)).toBe("random_vs_ai");
    expect(shapeOf(randomVsRunbook.tournament.config)).toBe("other");
  });
});

describe("referenceOf", () => {
  it("compares the runbook and random Red with the Red AI vs Blue AI matchup", () => {
    const all = evaluation.matchups;

    expect(referenceOf(aiVsRunbook, all)).toBe(aiVsAi);
    expect(referenceOf(randomVsAi, all)).toBe(aiVsAi);
  });

  it("gives the Red AI vs Blue AI matchup and the others no reference", () => {
    const all = [...evaluation.matchups, randomVsRunbook];

    expect(referenceOf(aiVsAi, all)).toBeNull();
    expect(referenceOf(randomVsRunbook, all)).toBeNull();
  });

  it("has none without a Red AI vs Blue AI matchup in the series", () => {
    expect(referenceOf(aiVsRunbook, [aiVsRunbook, randomVsAi])).toBeNull();
  });

  it("requires the player the two matchups share to be the same model", () => {
    const otherRed = matchup({
      id: IDS.ai,
      red: { ...players.redAi, model: "claude-haiku-5-5" },
      blue: players.blueAi,
    });
    const otherBlue = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: { ...players.blueAi, model: "claude-haiku-5-5" },
    });

    expect(referenceOf(aiVsRunbook, [otherRed, aiVsRunbook])).toBeNull();
    expect(referenceOf(randomVsAi, [otherRed, randomVsAi])).toBe(otherRed);
    expect(referenceOf(randomVsAi, [otherBlue, randomVsAi])).toBeNull();
    expect(referenceOf(aiVsRunbook, [otherBlue, aiVsRunbook])).toBe(otherBlue);
  });

  it("takes the first of two candidates, in the order of the series", () => {
    const second = matchup({
      id: IDS.other,
      red: players.redAi,
      blue: players.blueAi,
    });

    expect(referenceOf(aiVsRunbook, [aiVsAi, second, aiVsRunbook])).toBe(
      aiVsAi,
    );
  });
});

describe("tabLabels", () => {
  it("labels the three matchups of the evaluation as the design does", () => {
    expect(tabLabels(evaluation.matchups)).toEqual([
      "Red IA contre Blue IA",
      "Blue IA contre runbook",
      "Red IA contre aléatoire",
    ]);
  });

  it("labels another matchup by the name of its tournament, or by its players", () => {
    const named = matchup({
      id: IDS.other,
      red: players.random,
      blue: players.runbook,
      name: "Baselines only",
    });

    expect(tabLabels([randomVsRunbook])).toEqual([
      "Red aléatoire contre Blue runbook",
    ]);
    expect(tabLabels([named])).toEqual(["Baselines only"]);
    expect(playersLabel(aiVsAi.tournament.config)).toBe(
      "Red IA contre Blue IA",
    );
  });

  it("falls back on the names when a shape appears twice, and numbers what still reads the same", () => {
    const opus = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      name: "Opus defends",
    });
    const haiku = matchup({
      id: IDS.other,
      red: players.redAi,
      blue: { ...players.blueAi, model: "claude-haiku-5-5" },
      name: "Haiku defends",
    });
    const unnamed = matchup({
      id: IDS.other,
      red: players.redAi,
      blue: players.blueAi,
    });

    expect(tabLabels([opus, haiku, aiVsRunbook])).toEqual([
      "Opus defends",
      "Haiku defends",
      "Blue IA contre runbook",
    ]);
    expect(tabLabels([aiVsAi, unnamed])).toEqual([
      "Red IA contre Blue IA",
      "Red IA contre Blue IA (2)",
    ]);
  });
});

describe("matchupTabs", () => {
  it("makes one tab per matchup, in the order of the API", () => {
    const tabs = matchupTabs(sampleResults);

    expect(tabs.map((tab) => [tab.id, tab.label, tab.running])).toEqual([
      [SAMPLE_RUNBOOK, "Blue IA contre runbook", false],
      [SAMPLE_AI, "Red IA contre Blue IA", true],
    ]);
  });

  it("asks the question of each matchup of the evaluation", () => {
    const tabs = matchupTabs(
      results(IDS.ai, [...evaluation.matchups, randomVsRunbook]),
    );

    expect(tabs.map((tab) => tab.question)).toEqual([
      "Le match principal : qui prend le dessus quand les deux camps sont des IA ?",
      "L'IA en défense fait-elle mieux qu'un script à règles fixes ?",
      "L'IA en attaque fait-elle plus de dégâts que le hasard ?",
      "Comment Blue a-t-il tenu dans cette confrontation ?",
    ]);
  });

  it("compares Blue AI with the runbook, against the same Red", () => {
    const tab = tabOf(matchupTabs(evaluation), IDS.runbook);

    expect(tab.comparison).toBe("defence");
    expect(tab.a).toEqual({ label: "Blue IA", matchup: aiVsAi });
    expect(tab.b).toEqual({ label: "Blue runbook", matchup: aiVsRunbook });
  });

  it("compares Blue against random Red with Blue against Red AI", () => {
    const tab = tabOf(matchupTabs(evaluation), IDS.random);

    expect(tab.comparison).toBe("attack");
    expect(tab.a).toEqual({
      label: "Face au Red aléatoire",
      matchup: randomVsAi,
    });
    expect(tab.b).toEqual({ label: "Face à Red IA", matchup: aiVsAi });
  });

  it("shows the main match and the matchups without reference alone", () => {
    const tabs = matchupTabs(
      results(IDS.runbook, [aiVsRunbook, randomVsRunbook]),
    );
    const main = tabOf(matchupTabs(evaluation), IDS.ai);

    expect(main.comparison).toBe("single");
    expect(main.a).toEqual({ label: "Blue IA", matchup: aiVsAi });
    expect(main.b).toBeNull();
    expect(main.unmatched).toBeNull();
    expect(
      tabs.map((tab) => [tab.comparison, tab.a.label, tab.b, tab.unmatched]),
    ).toEqual([
      ["single", "Blue runbook", null, "ai_vs_runbook"],
      ["single", "Blue runbook", null, null],
    ]);
  });

  it("marks a random Red matchup without its reference as unmatched", () => {
    const [tab] = matchupTabs(results(IDS.random, [randomVsAi]));

    expect(tab?.comparison).toBe("single");
    expect(tab?.unmatched).toBe("random_vs_ai");
    expect(tabOf(matchupTabs(evaluation), IDS.random).unmatched).toBeNull();
  });
});

describe("selectedTab", () => {
  const tabs = matchupTabs(evaluation);

  it("shows the matchup the address names", () => {
    expect(selectedTab(tabs, IDS.ai, IDS.random)?.id).toBe(IDS.random);
  });

  it("shows the requested tournament otherwise, or the first tab", () => {
    expect(selectedTab(tabs, IDS.runbook, null)?.id).toBe(IDS.runbook);
    expect(selectedTab(tabs, IDS.runbook, "unknown")?.id).toBe(IDS.runbook);
    expect(selectedTab(tabs, "unknown", null)?.id).toBe(IDS.ai);
    expect(selectedTab([], IDS.ai, null)).toBeNull();
  });
});

describe("faultRows", () => {
  it("pairs the two series kind by kind, in the order of the catalogue", () => {
    const ai = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      byFault: { pod_kill: stats(3, 3), packet_loss: stats(1, 4) },
    });
    const runbook = matchup({
      id: IDS.runbook,
      red: players.redAi,
      blue: players.runbook,
      byFault: { pod_kill: stats(3, 3), packet_loss: stats(0, 2) },
    });
    const tab = tabOf(matchupTabs(results(IDS.ai, [ai, runbook])), IDS.runbook);

    const rows = faultRows(tab);

    expect(rows.map((row) => row.kind)).toEqual([
      "pod_kill",
      "network_latency",
      "packet_loss",
      "http_error",
      "cpu_stress",
      "memory_stress",
      "bad_config",
      "scale_to_zero",
    ]);
    expect(rows[0]).toEqual({
      kind: "pod_kill",
      a: stats(3, 3),
      b: stats(3, 3),
      advantage: "tie",
    });
    expect(rows[2]?.advantage).toBe("subject");
    expect(rows[1]?.advantage).toBeNull();
  });

  it("keeps a kind only one series lists, with nothing to compare", () => {
    const ai = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
    });
    const narrow: MatchupResults = {
      ...matchup({
        id: IDS.runbook,
        red: players.redAi,
        blue: players.runbook,
      }),
      by_fault: [{ kind: "scale_to_zero", stats: stats(1, 1) }],
    };
    const wide: MatchupResults = {
      ...ai,
      by_fault: [{ kind: "pod_kill", stats: stats(1, 2) }],
    };
    const tab = tabOf(
      matchupTabs(results(IDS.ai, [wide, narrow])),
      IDS.runbook,
    );

    expect(faultRows(tab)).toEqual([
      { kind: "pod_kill", a: stats(1, 2), b: null, advantage: null },
      { kind: "scale_to_zero", a: null, b: stats(1, 1), advantage: null },
    ]);
  });

  it("has no series B nor advantage on a tab alone", () => {
    const tab = tabOf(matchupTabs(sampleResults), SAMPLE_AI);

    expect(faultRows(tab).every((row) => row.b === null)).toBe(true);
    expect(faultRows(tab).every((row) => row.advantage === null)).toBe(true);
  });
});

describe("overviewOf", () => {
  it("names the series, counts its matchups and the rounds played", () => {
    expect(overviewOf(sampleResults)).toEqual({
      name: "december-eval",
      isSeries: true,
      matchups: 2,
      played: 4,
      total: 22,
    });
  });

  it("names a tournament without a series by its name, or not at all", () => {
    const named = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      series: null,
      name: "Friday rehearsal",
      roundsFinished: 5,
      configRounds: 5,
    });
    const anonymous = {
      ...named,
      tournament: {
        ...named.tournament,
        config: { ...named.tournament.config, name: null },
      },
    };

    expect(overviewOf(results(IDS.ai, [named]))).toEqual({
      name: "Friday rehearsal",
      isSeries: false,
      matchups: 1,
      played: 5,
      total: 5,
    });
    expect(overviewOf(results(IDS.ai, [anonymous])).name).toBeNull();
  });
});

describe("isRunning", () => {
  it("says whether a matchup is still being played", () => {
    expect(isRunning(sampleResults)).toBe(true);
    expect(isRunning(evaluation)).toBe(false);
  });
});

describe("statusesOf", () => {
  it("says which matchups of the tab are not finished, its own first", () => {
    const tabs = matchupTabs(sampleResults);
    const runbookTab = tabOf(tabs, SAMPLE_RUNBOOK);

    expect(statusesOf(runbookTab, tabs)).toEqual([
      {
        id: SAMPLE_AI,
        status: "running",
        label: "Red IA contre Blue IA",
        finished: 2,
        total: 20,
        reason: null,
      },
    ]);
  });

  it("gives the reason of a stopped matchup, and nothing for a finished one", () => {
    const stopped = matchup({
      id: IDS.runbook,
      red: players.redAi,
      blue: players.runbook,
      status: "stopped",
      stopReason: "the target did not come back to green",
      roundsFinished: 7,
    });
    const tabs = matchupTabs(results(IDS.runbook, [aiVsAi, stopped]));

    expect(statusesOf(tabOf(tabs, IDS.runbook), tabs)).toEqual([
      {
        id: IDS.runbook,
        status: "stopped",
        label: "Blue IA contre runbook",
        finished: 7,
        total: 20,
        reason: "the target did not come back to green",
      },
    ]);
    expect(statusesOf(tabOf(tabs, IDS.ai), tabs)).toEqual([]);
  });
});
