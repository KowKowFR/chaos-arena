/**
 * The "Key takeaways" of a tab. The contract has no producer for them
 * (docs/read-api.md, open point 19), so they are not written by anyone:
 * they are facts read from the rows of the tab by a fixed rule, each with
 * the numbers it rests on.
 *
 * A tab that compares two series (A and B) says, over the kinds of fault
 * played by both:
 * 1. where A is furthest ahead of B: the largest gap between the two
 *    resolution rates, compared exactly;
 * 2. where B is furthest ahead of A, the same way;
 * 3. how many kinds are tied and how many could not be compared.
 *
 * A tab with one series says where Blue resolved the largest share of its
 * rounds, where it resolved the smallest, and how many kinds were not
 * played.
 *
 * A tie between two kinds goes to the one with more rounds, then to the
 * first in the order of the catalogue.
 */
import { messages } from "../../i18n/index.ts";
import type {
  DefenceStats,
  MatchupResults,
  RoundSummary,
} from "../../types/index.ts";
import type { FaultRow, MatchupTab } from "./matchups.ts";
import { compareGaps, compareRates } from "./stats.ts";

const t = messages.results;
const w = t.takeaways;

/** The colour of the dot: whom the fact favours. */
export type TakeawayTone = "blue" | "red" | "muted";

export type Takeaway = { tone: TakeawayTone; text: string };

/** The rows of the tab whose kind both series played. */
type Compared = FaultRow & { a: DefenceStats; b: DefenceStats };

function isCompared(row: FaultRow): row is Compared {
  return row.a !== null && row.b !== null && row.advantage !== null;
}

/**
 * The first row of `rows` (kept in catalogue order) that `before` ranks
 * highest, the one with more rounds on a tie.
 */
function first<T extends FaultRow>(
  rows: readonly T[],
  before: (x: T, y: T) => number,
  roundsOf: (row: T) => number,
): T | null {
  let best: T | null = null;
  for (const row of rows) {
    if (best === null) {
      best = row;
      continue;
    }
    const order = before(row, best) || roundsOf(row) - roundsOf(best);
    if (order > 0) {
      best = row;
    }
  }
  return best;
}

const faultLabel = (row: FaultRow) => t.faults[row.kind] ?? row.kind;
const ofRounds = (stats: DefenceStats) =>
  w.ofRounds(stats.resolved, stats.rounds);

function comparedTakeaways(
  rows: readonly FaultRow[],
  wording: typeof w.defence,
  aTone: TakeawayTone,
): Takeaway[] {
  const compared = rows.filter(isCompared);
  if (compared.length === 0) {
    return [{ tone: "muted", text: w.nothingCompared }];
  }
  const both = (row: Compared) => row.a.rounds + row.b.rounds;
  const aLead = first(
    compared.filter((row) => row.advantage === "subject"),
    (x, y) => compareGaps(x, y),
    both,
  );
  const bLead = first(
    compared.filter((row) => row.advantage === "reference"),
    (x, y) => compareGaps({ a: x.b, b: x.a }, { a: y.b, b: y.a }),
    both,
  );

  const takeaways: Takeaway[] = [
    aLead === null
      ? { tone: "muted", text: wording.aNone }
      : {
          tone: aTone,
          text: wording.aLead(
            faultLabel(aLead),
            ofRounds(aLead.a),
            ofRounds(aLead.b),
          ),
        },
    bLead === null
      ? { tone: "muted", text: wording.bNone }
      : {
          tone: "muted",
          text: wording.bLead(
            faultLabel(bLead),
            ofRounds(bLead.a),
            ofRounds(bLead.b),
          ),
        },
  ];

  const tied = compared.filter((row) => row.advantage === "tie").length;
  const notCompared = rows.length - compared.length;
  const rest = [
    tied > 0 ? w.tied(tied) : null,
    notCompared > 0 ? w.notCompared(notCompared) : null,
  ].filter((sentence) => sentence !== null);
  if (rest.length > 0) {
    takeaways.push({ tone: "muted", text: rest.join(" ") });
  }
  return takeaways;
}

type Played = FaultRow & { a: DefenceStats };

function singleTakeaways(rows: readonly FaultRow[]): Takeaway[] {
  const played = rows.filter(
    (row): row is Played => row.a !== null && row.a.rounds > 0,
  );
  if (played.length === 0) {
    return [{ tone: "muted", text: w.nothingYet }];
  }
  const roundsOf = (row: Played) => row.a.rounds;
  const best = first(played, (x, y) => compareRates(x.a, y.a), roundsOf);
  const weakest = first(played, (x, y) => compareRates(y.a, x.a), roundsOf);

  const takeaways: Takeaway[] = [];
  if (best !== null) {
    takeaways.push({
      tone: "blue",
      text: w.best(faultLabel(best), best.a.resolved, best.a.rounds),
    });
  }
  if (
    weakest !== null &&
    best !== null &&
    compareRates(weakest.a, best.a) < 0
  ) {
    takeaways.push({
      tone: "red",
      text: w.weakest(
        faultLabel(weakest),
        weakest.a.resolved,
        weakest.a.rounds,
      ),
    });
  }
  const notPlayed = rows.length - played.length;
  if (notPlayed > 0) {
    takeaways.push({ tone: "muted", text: w.notPlayed(notPlayed) });
  }
  return takeaways;
}

/** The takeaways of `tab`, from its rows (`faultRows(tab)`). */
export function takeawaysOf(
  tab: MatchupTab,
  rows: readonly FaultRow[],
): Takeaway[] {
  switch (tab.comparison) {
    case "defence":
      return comparedTakeaways(rows, w.defence, "blue");
    case "attack":
      return comparedTakeaways(rows, w.attack, "red");
    case "single":
      return singleTakeaways(rows);
  }
}

/** The latest finished round Red won: the replay the takeaways link to. */
export function latestLostRound(matchup: MatchupResults): RoundSummary | null {
  for (let index = matchup.rounds.length - 1; index >= 0; index -= 1) {
    const summary = matchup.rounds[index];
    if (
      summary !== undefined &&
      summary.round.phase === "finished" &&
      summary.round.winner === "red"
    ) {
      return summary;
    }
  }
  return null;
}
