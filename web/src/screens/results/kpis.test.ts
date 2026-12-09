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
      ["Score actuel", "Blue 170 · Red 160", "1 manche sur 2 pour Blue"],
      ["Détection médiane", "28 s", "après le début de l'attaque"],
      ["MTTR médian", "48 s", "jusqu'au retour au vert"],
      [
        "Diagnostics corrects",
        "50\u00a0%",
        "1 manche sur 2 · 3 tentatives maximum",
      ],
    ]);
  });

  it("calls the score final once the matchup is over", () => {
    const tab = tabOf(matchupTabs(finishedSampleResults), SAMPLE_AI);

    expect(kpisOf(tab)[0]?.label).toBe("Score final");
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
      [
        "Score actuel",
        "Blue 0 · Red 0",
        "aucune manche terminée pour l'instant",
      ],
      [
        "Détection médiane",
        "–",
        "aucune manche terminée à mesurer pour l'instant",
      ],
      ["MTTR médian", "–", "aucune manche terminée à mesurer pour l'instant"],
      [
        "Diagnostics corrects",
        "–",
        "aucune manche terminée à mesurer pour l'instant",
      ],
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
      ["Score final", "Blue -15 · Red 420", "0 manche sur 3 pour Blue"],
      ["Détection médiane", "–", "aucune panne détectée"],
      ["MTTR médian", "–", "aucune manche résolue"],
      [
        "Diagnostics corrects",
        "0\u00a0%",
        "0 manche sur 3 · 3 tentatives maximum",
      ],
    ]);
  });
});

describe("Blue AI vs runbook: resolved, detection, network faults, useless actions", () => {
  it("puts the AI first and the script second", () => {
    const tab = tabOf(matchupTabs(sampleResults), SAMPLE_RUNBOOK);

    expect(cards(kpisOf(tab))).toEqual([
      [
        "Manches résolues",
        "IA 50\u00a0% · script 50\u00a0%",
        "sur 2 manches chacun",
      ],
      [
        "Détection médiane",
        "IA 28 s · script 12 s",
        "le script détecte plus vite",
      ],
      [
        "Pannes réseau résolues",
        "IA 0\u00a0% · script –",
        "latence, perte de paquets, réponses en erreur",
      ],
      ["Actions inutiles", "IA 1 · script 0", "sur les manches terminées"],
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
      [
        "Manches résolues",
        "IA 35\u00a0% · script 71\u00a0%",
        "sur 17 et 7 manches",
      ],
      ["Détection médiane", "IA 9 s · script 12 s", "l'IA détecte plus vite"],
      [
        "Pannes réseau résolues",
        "IA 75\u00a0% · script 0\u00a0%",
        "latence, perte de paquets, réponses en erreur",
      ],
      ["Actions inutiles", "IA 4 · script 0", "sur les manches terminées"],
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
      "la même médiane pour les deux",
    );
    expect(kpisOf(tabOf(same(null), IDS.runbook))[1]?.sub).toBe(
      "après le début de l'attaque",
    );
    expect(kpisOf(tabOf(same(null), IDS.runbook))[0]?.sub).toBe(
      "aucune manche terminée à mesurer pour l'instant",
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
        "Points pris par Red",
        "IA 2\u202f780 · aléatoire 1\u202f960",
        "sur 20 et 19 manches",
      ],
      [
        "Pannes non détectées",
        "IA 4 · aléatoire 1",
        "non détectées avant la fin de la manche",
      ],
      ["Cible préférée de Red IA", "tasks", "11 attaques sur 20"],
      [
        "Attaques sans effet",
        "IA 1 · aléatoire 5",
        "la panne n'a pas dégradé la cible",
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

    expect(kpisOf(tab)[0]?.sub).toBe("aucune manche jouée pour l'instant");
  });

  it("has no favourite target before any attack is counted", () => {
    const quiet = {
      ...ai,
      red: {
        attacks_by_target: {},
        favourite_target: null,
        ineffective_attacks: 0,
        combined_attacks: 0,
      },
    };
    const tab = tabOf(
      matchupTabs(results(IDS.random, [quiet, random])),
      IDS.random,
    );

    expect(cards(kpisOf(tab))[2]).toEqual([
      "Cible préférée de Red IA",
      "–",
      "aucune attaque comptée pour l'instant",
    ]);
  });
});

describe("formatParts", () => {
  const parts: KpiPart[] = [
    { side: "IA", figure: { type: "percent", value: 82 } },
    { side: "script", figure: { type: "percent", value: null } },
    { side: null, figure: { type: "duration", ms: 168_000 } },
    { side: null, figure: { type: "count", value: 3420 } },
    { side: null, figure: { type: "text", text: "tasks" } },
  ];

  it("writes every number at the share of the count-up", () => {
    expect(formatParts(parts, { progress: 0 })).toBe(
      "IA 0\u00a0% · script – · 0 s · 0 · tasks",
    );
    expect(formatParts(parts, { progress: 0.5 })).toBe(
      "IA 41\u00a0% · script – · 1 min 24 s · 1\u202f710 · tasks",
    );
    expect(formatParts(parts)).toBe(
      "IA 82\u00a0% · script – · 2 min 48 s · 3\u202f420 · tasks",
    );
  });

  it("says a missing number in words for a screen reader", () => {
    expect(formatParts(parts, { spoken: true })).toBe(
      "IA 82\u00a0% · script aucune valeur · 2 min 48 s · 3\u202f420 · tasks",
    );
  });
});
