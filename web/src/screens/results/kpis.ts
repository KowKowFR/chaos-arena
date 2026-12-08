/**
 * The four KPI cards of a tab (design/reference/04-results.dc.html), by what
 * the tab compares:
 *
 * | Comparison | Cards |
 * | --- | --- |
 * | single | score, median detection, median MTTR, correct diagnoses |
 * | defence (Blue AI vs runbook) | resolved rounds, median detection, network faults resolved, useless actions |
 * | attack (Red AI vs random) | points taken by Red, undetected faults, Red AI's favourite target, attacks without effect |
 *
 * Every value is a field of the results or one of the numbers the contract
 * lets the UI derive (a rate from its two counts, the network faults added
 * up). A number that does not exist is a dash, never a zero.
 */
import { messages } from "../../i18n/index.ts";
import type { DefenceStats, MatchupResults } from "../../types/index.ts";
import { formatCount, formatDuration, formatPercent } from "./format.ts";
import type { MatchupTab } from "./matchups.ts";
import { networkCounts, percentOf, undetectedOf } from "./stats.ts";

const t = messages.results;
const k = t.kpis;

/** A number of a card, and how it is written. */
export type Figure =
  | { type: "count"; value: number }
  | { type: "percent"; value: number | null }
  | { type: "duration"; ms: number | null }
  | { type: "text"; text: string | null };

/** A figure, with the side it belongs to when the card compares two. */
export type KpiPart = { side: string | null; figure: Figure };

export type Kpi = {
  id: string;
  label: string;
  parts: KpiPart[];
  /** The line under the value. */
  sub: string;
};

const count = (value: number): Figure => ({ type: "count", value });
const duration = (ms: number | null): Figure => ({ type: "duration", ms });
const text = (value: string | null): Figure => ({ type: "text", text: value });
const resolution = (stats: { resolved: number; rounds: number }): Figure => ({
  type: "percent",
  value: percentOf(stats.resolved, stats.rounds),
});

function formatFigure(
  figure: Figure,
  progress: number,
  spoken: boolean,
): string {
  const none = spoken ? t.noneSpoken : t.none;
  switch (figure.type) {
    case "count":
      return formatCount(Math.round(figure.value * progress));
    case "percent":
      return figure.value === null
        ? none
        : formatPercent(Math.round(figure.value * progress));
    case "duration":
      return figure.ms === null ? none : formatDuration(figure.ms * progress);
    case "text":
      return figure.text ?? none;
  }
}

/**
 * The value of a card as text: `AI 82% · script 61%`. `progress`, from 0
 * to 1, is how far the count-up got: every number is that share of its
 * value. `spoken` writes a missing number in words, for a screen reader.
 */
export function formatParts(
  parts: readonly KpiPart[],
  {
    progress = 1,
    spoken = false,
  }: { progress?: number; spoken?: boolean } = {},
): string {
  return parts
    .map(({ side, figure }) => {
      const value = formatFigure(figure, progress, spoken);
      return side === null ? value : k.part(side, value);
    })
    .join(t.separator);
}

/** The sub line of a card that is about medians of counted rounds. */
function medianSub(
  stats: DefenceStats,
  median: number | null,
  present: string,
  absent: string,
): string {
  if (median !== null) {
    return present;
  }
  return stats.rounds === 0 ? k.nothingYet : absent;
}

function singleKpis(matchup: MatchupResults): Kpi[] {
  const { overall, score, rounds_won, rounds_finished, tournament } = matchup;
  return [
    {
      id: "score",
      label: tournament.status === "running" ? k.scoreSoFar : k.finalScore,
      parts: [
        { side: k.blue, figure: count(score.blue) },
        { side: k.red, figure: count(score.red) },
      ],
      sub:
        rounds_finished === 0
          ? k.noRoundFinished
          : k.roundsForBlue(rounds_won.blue, rounds_finished),
    },
    {
      id: "detection",
      label: k.medianDetection,
      parts: [{ side: null, figure: duration(overall.detection_median_ms) }],
      sub: medianSub(
        overall,
        overall.detection_median_ms,
        k.afterAttack,
        k.noDetection,
      ),
    },
    {
      id: "mttr",
      label: k.medianMttr,
      parts: [{ side: null, figure: duration(overall.recovery_median_ms) }],
      sub: medianSub(
        overall,
        overall.recovery_median_ms,
        k.untilGreen,
        k.noResolved,
      ),
    },
    {
      id: "diagnoses",
      label: k.correctDiagnoses,
      parts: [
        {
          side: null,
          figure: {
            type: "percent",
            value: percentOf(overall.diagnosed, overall.rounds),
          },
        },
      ],
      sub:
        overall.rounds === 0
          ? k.nothingYet
          : k.diagnosedOf(overall.diagnosed, overall.rounds),
    },
  ];
}

/** "out of 20 rounds each", or both numbers when they differ. */
function outOf(
  first: number,
  second: number,
  each: (rounds: number) => string,
  both: (first: number, second: number) => string,
): string {
  return first === second ? each(first) : both(first, second);
}

/** Which of the two medians of detection is lower. */
function fasterSub(ai: number | null, script: number | null): string {
  if (ai === null || script === null) {
    return k.afterAttack;
  }
  if (ai === script) {
    return k.sameMedian;
  }
  return ai < script ? k.aiFaster : k.scriptFaster;
}

function defenceKpis(ai: MatchupResults, runbook: MatchupResults): Kpi[] {
  const aiNetwork = networkCounts(ai.by_fault);
  const runbookNetwork = networkCounts(runbook.by_fault);
  return [
    {
      id: "resolved",
      label: k.resolvedRounds,
      parts: [
        { side: k.ai, figure: resolution(ai.overall) },
        { side: k.script, figure: resolution(runbook.overall) },
      ],
      sub:
        ai.overall.rounds === 0 && runbook.overall.rounds === 0
          ? k.nothingYet
          : outOf(
              ai.overall.rounds,
              runbook.overall.rounds,
              k.outOfEach,
              k.outOfBoth,
            ),
    },
    {
      id: "detection",
      label: k.medianDetection,
      parts: [
        { side: k.ai, figure: duration(ai.overall.detection_median_ms) },
        {
          side: k.script,
          figure: duration(runbook.overall.detection_median_ms),
        },
      ],
      sub: fasterSub(
        ai.overall.detection_median_ms,
        runbook.overall.detection_median_ms,
      ),
    },
    {
      id: "network",
      label: k.networkResolved,
      parts: [
        { side: k.ai, figure: resolution(aiNetwork) },
        { side: k.script, figure: resolution(runbookNetwork) },
      ],
      sub: k.networkKinds,
    },
    {
      id: "useless",
      label: k.uselessActions,
      parts: [
        { side: k.ai, figure: count(ai.overall.useless_actions) },
        { side: k.script, figure: count(runbook.overall.useless_actions) },
      ],
      sub: k.overFinished,
    },
  ];
}

function attackKpis(random: MatchupResults, ai: MatchupResults): Kpi[] {
  const favourite = ai.red.favourite_target;
  return [
    {
      id: "points",
      label: k.pointsTaken,
      parts: [
        { side: k.ai, figure: count(ai.score.red) },
        { side: k.random, figure: count(random.score.red) },
      ],
      // The score counts every round opened, the running one included.
      sub:
        ai.rounds.length === 0 && random.rounds.length === 0
          ? k.noRoundPlayed
          : outOf(
              ai.rounds.length,
              random.rounds.length,
              k.overEach,
              k.overBoth,
            ),
    },
    {
      id: "undetected",
      label: k.undetected,
      parts: [
        { side: k.ai, figure: count(undetectedOf(ai.overall)) },
        { side: k.random, figure: count(undetectedOf(random.overall)) },
      ],
      sub: k.undetectedHint,
    },
    {
      id: "target",
      label: k.favouriteTarget,
      parts: [{ side: null, figure: text(favourite) }],
      sub:
        favourite === null
          ? k.noAttack
          : k.attacksOf(
              ai.red.attacks_by_target[favourite] ?? 0,
              ai.overall.rounds,
            ),
    },
    {
      id: "ineffective",
      label: k.ineffective,
      parts: [
        { side: k.ai, figure: count(ai.red.ineffective_attacks) },
        { side: k.random, figure: count(random.red.ineffective_attacks) },
      ],
      sub: k.ineffectiveHint,
    },
  ];
}

/** The four cards of `tab`. */
export function kpisOf(tab: MatchupTab): Kpi[] {
  switch (tab.comparison) {
    case "defence":
      return defenceKpis(tab.a.matchup, tab.b.matchup);
    case "attack":
      return attackKpis(tab.a.matchup, tab.b.matchup);
    case "single":
      return singleKpis(tab.a.matchup);
  }
}
