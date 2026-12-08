/**
 * The numbers the Results screen derives itself, by the rules of
 * docs/read-api.md (Derived numbers): rates from their two counts, the
 * advantage between two sets of rounds, the network faults. Everything else
 * is shown as the referee computed it.
 */
import type { DefenceStats, FaultKind, FaultStats } from "../../types/index.ts";

/** Position of each kind of fault in the catalogue (`FaultKind`). */
const CATALOGUE: Record<FaultKind, number> = {
  pod_kill: 0,
  network_latency: 1,
  packet_loss: 2,
  http_error: 3,
  cpu_stress: 4,
  memory_stress: 5,
  bad_config: 6,
  scale_to_zero: 7,
};

/**
 * Where `kind` comes in the catalogue. A kind this build does not know (the
 * referee may add some) comes after the others.
 */
export function catalogueOrder(kind: FaultKind): number {
  return CATALOGUE[kind] ?? Object.keys(CATALOGUE).length;
}

/** The three kinds of the "Network faults resolved" KPI. */
export const NETWORK_FAULTS: readonly FaultKind[] = [
  "network_latency",
  "packet_loss",
  "http_error",
];

/**
 * `count / total`, between 0 and 1. `null` when `total` is 0: there is no
 * rate then, which is not a rate of zero.
 */
export function rateOf(count: number, total: number): number | null {
  return total === 0 ? null : count / total;
}

/** The rate of `count / total` as a whole percent; `null` without rounds. */
export function percentOf(count: number, total: number): number | null {
  const rate = rateOf(count, total);
  return rate === null ? null : Math.round(rate * 100);
}

/** Who is ahead between two sets of rounds. */
export type Advantage = "subject" | "reference" | "tie";

/**
 * The advantage between two sets of rounds, as `DefenceStats::compare_resolution`
 * defines it: the higher resolution rate wins, compared exactly as
 * `subject.resolved × reference.rounds` against
 * `reference.resolved × subject.rounds`, never as rounded percentages.
 * `null` when either set has no round: there is nothing to compare.
 */
export function advantage(
  subject: DefenceStats,
  reference: DefenceStats,
): Advantage | null {
  if (subject.rounds === 0 || reference.rounds === 0) {
    return null;
  }
  const ours = subject.resolved * reference.rounds;
  const theirs = reference.resolved * subject.rounds;
  if (ours === theirs) {
    return "tie";
  }
  return ours > theirs ? "subject" : "reference";
}

/**
 * The resolved and counted rounds of the network faults, added up: counts
 * add up where percentages do not (docs/read-api.md).
 */
export function networkCounts(byFault: readonly FaultStats[]): {
  resolved: number;
  rounds: number;
} {
  return byFault
    .filter((row) => NETWORK_FAULTS.includes(row.kind))
    .reduce(
      (sum, row) => ({
        resolved: sum.resolved + row.stats.resolved,
        rounds: sum.rounds + row.stats.rounds,
      }),
      { resolved: 0, rounds: 0 },
    );
}

/** Faults Blue never detected before the end of their round. */
export function undetectedOf(stats: DefenceStats): number {
  return Math.max(0, stats.rounds - stats.detected);
}

/** A rate as an exact fraction. */
type Fraction = { numerator: number; denominator: number };

/**
 * The sign of `x − y` for two fractions with positive denominators, computed
 * on integers so that equal rates compare equal.
 */
function compareFractions(x: Fraction, y: Fraction): number {
  return Math.sign(x.numerator * y.denominator - y.numerator * x.denominator);
}

/**
 * The order of two resolution rates: positive when `x` resolves a larger
 * share of its rounds than `y`. Both must have rounds.
 */
export function compareRates(x: DefenceStats, y: DefenceStats): number {
  return compareFractions(
    { numerator: x.resolved, denominator: x.rounds },
    { numerator: y.resolved, denominator: y.rounds },
  );
}

/**
 * The order of two gaps between resolution rates, `a − b` of each pair:
 * positive when the first gap is the larger. Every set must have rounds.
 */
export function compareGaps(
  first: { a: DefenceStats; b: DefenceStats },
  second: { a: DefenceStats; b: DefenceStats },
): number {
  const gap = ({ a, b }: { a: DefenceStats; b: DefenceStats }): Fraction => ({
    numerator: a.resolved * b.rounds - b.resolved * a.rounds,
    denominator: a.rounds * b.rounds,
  });
  return compareFractions(gap(first), gap(second));
}
