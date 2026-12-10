/**
 * The standings of a series (the "Standings" section of the Results
 * screen): who beat whom in one-on-one duels, and who is the best attacker
 * and the best defender, over every round of every tournament of the series.
 *
 * Everything is computed from the rounds of the results
 * (`MatchupResults.rounds`): each round says who played each side
 * (`players`), who won, and what Blue did. A round counts once it is
 * finished with an attack applied and a winner; a stopped round, one that
 * ended before an attack, or one recorded before the referee kept its
 * players, counts nowhere.
 */
import type {
  BluePlayer,
  RedPlayer,
  RoundSummary,
  Side,
  TournamentResults,
} from "../../types/index.ts";

/** Who played a side: a model by its id, or a baseline. */
export type Contender = {
  /** `claude-opus-5-5`, or `random` / `runbook` for a baseline. */
  key: string;
  /** A model, or a baseline that plays without a model. */
  baseline: boolean;
};

function contenderOf(player: RedPlayer | BluePlayer): Contender {
  return player.kind === "ai"
    ? { key: player.model, baseline: false }
    : { key: player.kind, baseline: true };
}

/** A round that counts, with who played each side. */
type CountedRound = {
  summary: RoundSummary;
  red: Contender;
  blue: Contender;
  winner: Side;
};

function counted(rounds: readonly RoundSummary[]): CountedRound[] {
  const out: CountedRound[] = [];
  for (const summary of rounds) {
    const { round, players, attack } = summary;
    if (
      round.phase !== "finished" ||
      round.winner === null ||
      attack === null ||
      players === null
    ) {
      continue;
    }
    out.push({
      summary,
      red: contenderOf(players.red),
      blue: contenderOf(players.blue),
      winner: round.winner,
    });
  }
  return out;
}

/** Every counted round of the series, each round once. */
function seriesRounds(results: TournamentResults): CountedRound[] {
  const seen = new Set<string>();
  const all: RoundSummary[] = [];
  for (const matchup of results.matchups) {
    for (const summary of matchup.rounds) {
      if (!seen.has(summary.round.id)) {
        seen.add(summary.round.id);
        all.push(summary);
      }
    }
  }
  return counted(all);
}

/** The median of `values`, `null` when there is none. */
export function median(values: readonly number[]): number | null {
  if (values.length === 0) {
    return null;
  }
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1
    ? (sorted[middle] ?? null)
    : ((sorted[middle - 1] ?? 0) + (sorted[middle] ?? 0)) / 2;
}

/**
 * The start of the justification of an attack the Red agent drew at random
 * because its model gave none the referee accepted (`FALLBACK_JUSTIFICATION`
 * of `crates/agents/src/red/agent.rs`). The random baseline draws through
 * the same path, so it only means a fallback for a model.
 */
export const FALLBACK_PREFIX = "Fallback:";

function isFallback(round: CountedRound): boolean {
  return (
    !round.red.baseline &&
    (round.summary.attack?.justification ?? "").startsWith(FALLBACK_PREFIX)
  );
}

/** Declarations of Blue that were not `correct`. */
function mistakes(summary: RoundSummary): number {
  return summary.diagnoses.filter((graded) => graded.outcome !== "correct")
    .length;
}

// --- Duels ---------------------------------------------------------------

/** One round of a duel, as the strip of the duel shows it. */
export type DuelRound = {
  id: string;
  number: number;
  /** Which of the two attacked: `0` for `models[0]`, `1` for `models[1]`. */
  attacker: 0 | 1;
  /** Which of the two won the round. */
  winner: 0 | 1;
  /** Red's time to attack, Blue's time on the round. */
  attackMs: number | null;
  defenceMs: number | null;
  /** The side that won, for the tooltip. */
  side: Side;
};

/** Two models that played each other, in either role. */
export type Duel = {
  /** The two models, the winner of the duel first. */
  models: [string, string];
  /** Rounds won by each, in the order of `models`. */
  wins: [number, number];
  /** `null` for a draw. */
  winner: string | null;
  rounds: DuelRound[];
};

/**
 * The duels of the series: every pair of two different models that played
 * each other, with the rounds each won, attacking or defending. A duel with
 * more wins on one side is won by it; an even one is a draw. Duels are
 * ordered by their number of rounds, the longest first.
 */
export function duels(results: TournamentResults): Duel[] {
  const byPair = new Map<string, CountedRound[]>();
  for (const round of seriesRounds(results)) {
    if (round.red.baseline || round.blue.baseline) {
      continue;
    }
    if (round.red.key === round.blue.key) {
      continue;
    }
    const pair = [round.red.key, round.blue.key].sort().join("\u0000");
    byPair.set(pair, [...(byPair.get(pair) ?? []), round]);
  }

  const out: Duel[] = [];
  for (const [pair, rounds] of byPair) {
    const [first = "", second = ""] = pair.split("\u0000");
    const winsOf = (model: string) =>
      rounds.filter(
        (round) =>
          (round.winner === "red" ? round.red : round.blue).key === model,
      ).length;
    const firstWins = winsOf(first);
    const secondWins = winsOf(second);
    const models: [string, string] =
      secondWins > firstWins ? [second, first] : [first, second];
    const sorted = [...rounds].sort(
      (a, b) =>
        a.summary.round.opened_at.localeCompare(b.summary.round.opened_at) ||
        a.summary.round.number - b.summary.round.number,
    );
    out.push({
      models,
      wins: [winsOf(models[0]), winsOf(models[1])],
      winner: firstWins === secondWins ? null : models[0],
      rounds: sorted.map((round, index) => ({
        id: round.summary.round.id,
        number: index + 1,
        attacker: round.red.key === models[0] ? 0 : 1,
        attackMs: round.summary.attack_ms ?? null,
        defenceMs: round.summary.defence_ms ?? null,
        side: round.winner,
        winner:
          (round.winner === "red" ? round.red : round.blue).key === models[0]
            ? 0
            : 1,
      })),
    });
  }
  return out.sort((a, b) => b.rounds.length - a.rounds.length);
}

/**
 * The champion of the duels: the model that won the most duels, then the
 * most rounds in them. `null` without a duel, or when the first two are
 * even on both.
 */
export function champion(all: readonly Duel[]): string | null {
  const tally = new Map<string, { duels: number; rounds: number }>();
  for (const duel of all) {
    duel.models.forEach((model, index) => {
      const entry = tally.get(model) ?? { duels: 0, rounds: 0 };
      entry.rounds += duel.wins[index] ?? 0;
      if (duel.winner === model) {
        entry.duels += 1;
      }
      tally.set(model, entry);
    });
  }
  const ranked = [...tally.entries()].sort(
    ([, a], [, b]) => b.duels - a.duels || b.rounds - a.rounds,
  );
  const [first, second] = ranked;
  if (first === undefined) {
    return null;
  }
  if (
    second !== undefined &&
    second[1].duels === first[1].duels &&
    second[1].rounds === first[1].rounds
  ) {
    return null;
  }
  return first[0];
}

// --- Rankings ------------------------------------------------------------

/** One line of the attack ranking. */
export type AttackLine = Contender & {
  rank: number;
  played: number;
  /**
   * Rounds the model attacked with an attack of its own: not drawn at
   * random because it gave none (always `played` for a baseline).
   */
  chosen: number;
  /** Rounds won with an attack of its own. */
  won: number;
  /** `won / played`, from 0 to 1. */
  winRate: number;
  /** Declarations of Blue that were not correct, per round played. */
  mistakesPerRound: number;
  /** Median time Blue needed to name the attacked service. */
  detectionMedianMs: number | null;
  /** What Red's model cost, per round played. */
  costPerRoundMicroUsd: number;
};

/** One line of the defence ranking. */
export type DefenceLine = Contender & {
  rank: number;
  played: number;
  won: number;
  winRate: number;
  detectionMedianMs: number | null;
  /** Median time back to green, over the rounds won. */
  recoveryMedianMs: number | null;
  /** Declarations that were not correct, over all rounds. */
  mistakes: number;
  uselessActions: number;
  /** What Blue's model cost per round won; `null` without one. */
  costPerWinMicroUsd: number | null;
};

function groupBy(
  rounds: readonly CountedRound[],
  side: Side,
): Map<string, { contender: Contender; rounds: CountedRound[] }> {
  const groups = new Map<
    string,
    { contender: Contender; rounds: CountedRound[] }
  >();
  for (const round of rounds) {
    const contender = round[side];
    const group = groups.get(contender.key) ?? { contender, rounds: [] };
    group.rounds.push(round);
    groups.set(contender.key, group);
  }
  return groups;
}

function detections(rounds: readonly CountedRound[]): number[] {
  return rounds
    .map((round) => round.summary.detection_ms)
    .filter((ms): ms is number => ms !== null);
}

/** Gives each line its place: 1, 2, 2, 4... for lines `same` calls even. */
function ranked<T extends { rank: number }>(
  lines: T[],
  compare: (a: T, b: T) => number,
): T[] {
  lines.sort(compare);
  lines.forEach((line, index) => {
    const previous = lines[index - 1];
    line.rank =
      previous !== undefined && compare(previous, line) === 0
        ? previous.rank
        : index + 1;
  });
  return lines;
}

/**
 * The attackers of the series, best first: the most rounds won as Red with
 * an attack of their own (as a share of the rounds played), then the most
 * mistakes caused to Blue per round. A round won with an attack drawn at
 * random because the model gave none is not the model's win.
 */
export function attackRanking(results: TournamentResults): AttackLine[] {
  const lines: AttackLine[] = [];
  for (const { contender, rounds } of groupBy(
    seriesRounds(results),
    "red",
  ).values()) {
    const own = rounds.filter((round) => !isFallback(round));
    const won = own.filter((round) => round.winner === "red").length;
    const cost = rounds.reduce(
      (sum, round) => sum + round.summary.usage.red.cost_micro_usd,
      0,
    );
    lines.push({
      ...contender,
      rank: 0,
      played: rounds.length,
      chosen: own.length,
      won,
      winRate: won / rounds.length,
      mistakesPerRound:
        rounds.reduce((sum, round) => sum + mistakes(round.summary), 0) /
        rounds.length,
      detectionMedianMs: median(detections(rounds)),
      costPerRoundMicroUsd: cost / rounds.length,
    });
  }
  return ranked(
    lines,
    (a, b) => b.winRate - a.winRate || b.mistakesPerRound - a.mistakesPerRound,
  );
}

/**
 * The defenders of the series, best first: the most rounds won as Blue (as
 * a share), then the fewest mistakes per round, then the fastest
 * detection.
 */
export function defenceRanking(results: TournamentResults): DefenceLine[] {
  const lines: DefenceLine[] = [];
  for (const { contender, rounds } of groupBy(
    seriesRounds(results),
    "blue",
  ).values()) {
    const wins = rounds.filter((round) => round.winner === "blue");
    const cost = rounds.reduce(
      (sum, round) => sum + round.summary.usage.blue.cost_micro_usd,
      0,
    );
    lines.push({
      ...contender,
      rank: 0,
      played: rounds.length,
      won: wins.length,
      winRate: wins.length / rounds.length,
      detectionMedianMs: median(detections(rounds)),
      recoveryMedianMs: median(
        wins
          .map((round) => round.summary.recovery_ms)
          .filter((ms): ms is number => ms !== null),
      ),
      mistakes: rounds.reduce((sum, round) => sum + mistakes(round.summary), 0),
      uselessActions: rounds.reduce(
        (sum, round) => sum + round.summary.useless_actions,
        0,
      ),
      costPerWinMicroUsd: wins.length === 0 ? null : cost / wins.length,
    });
  }
  const perRound = (line: DefenceLine) => line.mistakes / line.played;
  return ranked(
    lines,
    (a, b) =>
      b.winRate - a.winRate ||
      perRound(a) - perRound(b) ||
      (a.detectionMedianMs ?? Infinity) - (b.detectionMedianMs ?? Infinity),
  );
}

// --- Specialities --------------------------------------------------------

/** The best contender of one side on one technology. */
export type Best = Contender & {
  won: number;
  played: number;
  /** Defence: median detection; attack: `null`. */
  detectionMedianMs: number | null;
  /** Another contender has exactly the same record. */
  tied: boolean;
  /**
   * The best of the technology is not the first of the overall ranking of
   * its side: a specialist.
   */
  specialist: boolean;
};

/** One technology: a fault kind or a service, with its best of each side. */
export type SpecialityRow = {
  key: string;
  rounds: number;
  defence: Best | null;
  attack: Best | null;
};

type Record_ = Contender & {
  won: number;
  played: number;
  detectionMedianMs: number | null;
};

function bestOf(
  records: Record_[],
  compare: (a: Record_, b: Record_) => number,
  leader: string | undefined,
): Best | null {
  const sorted = records
    .filter((record) => !record.baseline && record.won > 0)
    .sort(compare);
  const [first, second] = sorted;
  if (first === undefined) {
    return null;
  }
  return {
    ...first,
    tied: second !== undefined && compare(first, second) === 0,
    specialist: leader !== undefined && first.key !== leader,
  };
}

const byRate = (a: Record_, b: Record_) => b.won / b.played - a.won / a.played;

function defenceOf(rounds: readonly CountedRound[]): Record_[] {
  return [...groupBy(rounds, "blue").values()].map(
    ({ contender, rounds: own }) => ({
      ...contender,
      played: own.length,
      won: own.filter((round) => round.winner === "blue").length,
      detectionMedianMs: median(detections(own)),
    }),
  );
}

function attackOf(rounds: readonly CountedRound[]): Record_[] {
  return [...groupBy(rounds, "red").values()].map(
    ({ contender, rounds: own }) => ({
      ...contender,
      played: own.length,
      won: own.filter((round) => round.winner === "red" && !isFallback(round))
        .length,
      detectionMedianMs: null,
    }),
  );
}

function rows(
  rounds: readonly CountedRound[],
  keyOf: (round: CountedRound) => string | null,
  order: readonly string[],
  leaders: { defence: string | undefined; attack: string | undefined },
): SpecialityRow[] {
  const groups = new Map<string, CountedRound[]>();
  for (const round of rounds) {
    const key = keyOf(round);
    if (key !== null) {
      groups.set(key, [...(groups.get(key) ?? []), round]);
    }
  }
  return [...groups.entries()]
    .sort(
      ([a], [b]) =>
        (order.indexOf(a) + 1 || Infinity) - (order.indexOf(b) + 1 || Infinity),
    )
    .map(([key, group]) => ({
      key,
      rounds: group.length,
      defence: bestOf(
        defenceOf(group),
        (a, b) =>
          byRate(a, b) ||
          (a.detectionMedianMs ?? Infinity) -
            (b.detectionMedianMs ?? Infinity) ||
          b.played - a.played,
        leaders.defence,
      ),
      attack: bestOf(
        attackOf(group),
        (a, b) => byRate(a, b) || b.played - a.played,
        leaders.attack,
      ),
    }));
}

const FAULT_ORDER = [
  "pod_kill",
  "network_latency",
  "packet_loss",
  "http_error",
  "cpu_stress",
  "memory_stress",
  "bad_config",
  "scale_to_zero",
];
const SERVICE_ORDER = ["gateway", "tasks", "notifier"];

/**
 * The best model in defence and in attack on each technology: each fault
 * kind, and each service attacked. Baselines are left out, and a model
 * that won no round there is not a best: `null` when none did. A defender is best by the share of rounds won,
 * then the fastest detection; an attacker by the share of rounds won with
 * an attack of its own. `specialist` marks a best that is not the first
 * model of the overall ranking of its side.
 */
export function specialities(results: TournamentResults): {
  byFault: SpecialityRow[];
  byService: SpecialityRow[];
} {
  const rounds = seriesRounds(results);
  const leaders = {
    defence: defenceRanking(results).find((line) => !line.baseline)?.key,
    attack: attackRanking(results).find((line) => !line.baseline)?.key,
  };
  return {
    byFault: rows(
      rounds,
      (round) => round.summary.attack?.kind ?? null,
      FAULT_ORDER,
      leaders,
    ),
    byService: rows(
      rounds,
      (round) => round.summary.attack?.target ?? null,
      SERVICE_ORDER,
      leaders,
    ),
  };
}

// --- Overall ---------------------------------------------------------------

/** One line of the overall ranking: rounds won attacking and defending. */
export type OverallLine = Contender & {
  rank: number;
  played: number;
  won: number;
  wonAttacking: number;
  wonDefending: number;
  /** `won / played`, from 0 to 1. */
  winRate: number;
};

/**
 * Every model of the series, best first: the share of the rounds it won,
 * whichever side it played, then the most rounds won. Baselines are left
 * out: they are the yardstick, not contenders.
 */
export function overallRanking(results: TournamentResults): OverallLine[] {
  const lines = new Map<string, OverallLine>();
  const line = (contender: Contender) => {
    const found = lines.get(contender.key);
    if (found !== undefined) {
      return found;
    }
    const created: OverallLine = {
      ...contender,
      rank: 0,
      played: 0,
      won: 0,
      wonAttacking: 0,
      wonDefending: 0,
      winRate: 0,
    };
    lines.set(contender.key, created);
    return created;
  };
  for (const round of seriesRounds(results)) {
    for (const side of ["red", "blue"] as const) {
      const contender = round[side];
      if (contender.baseline) {
        continue;
      }
      const entry = line(contender);
      entry.played += 1;
      if (round.winner === side) {
        entry.won += 1;
        if (side === "red") {
          entry.wonAttacking += 1;
        } else {
          entry.wonDefending += 1;
        }
      }
    }
  }
  for (const entry of lines.values()) {
    entry.winRate = entry.played === 0 ? 0 : entry.won / entry.played;
  }
  return ranked(
    [...lines.values()],
    (a, b) => b.winRate - a.winRate || b.won - a.won,
  );
}

/** The first three places of a ranking, ties sharing a step. */
export function podium<T extends { rank: number }>(lines: readonly T[]): T[] {
  return lines.filter((line) => line.rank <= 3);
}
