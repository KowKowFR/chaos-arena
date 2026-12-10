/**
 * The fight between the two characters, as a story told from the public
 * facts of a round: who does what, in which sport, and one plain sentence
 * that says what just happened.
 *
 * The match is not a real fight: Red's attack is an offensive move, the
 * application suffering is Blue taking a hit, Blue investigating is Blue on
 * guard, a right diagnosis is Blue's counter, and the end of the round is a
 * knockdown. Red's answer sheet is not an input: the story never says which
 * fault Red chose.
 *
 * | Facts of the round                          | Red      | Blue     |
 * | ------------------------------------------- | -------- | -------- |
 * | no round                                    | `guard`  | `guard`  |
 * | finished, won by Blue                       | `down`   | `win`    |
 * | finished, won by Red                        | `win`    | `down`   |
 * | finished without a winner                   | `idle`   | `idle`   |
 * | recovering (Blue found the fault)           | `hit`    | `counter`|
 * | attack applied, last diagnosis wrong        | `attack` | `hit`    |
 * | attack applied, the application suffers     | `attack` | `hit`    |
 * | attack applied, Blue investigating          | `guard`  | `search` |
 * | attack applied, nothing else yet            | `attack` | `guard`  |
 * | before the attack                           | `search` | `guard`  |
 */
import { messages } from "../i18n/index.ts";
import type {
  DiagnosisOutcome,
  Phase,
  Side,
  SloSample,
} from "../types/index.ts";

const t = messages.fight;

export type Sport = "boxing" | "fencing" | "mma" | "hurdles" | "golf";

export const SPORTS: readonly Sport[] = [
  "boxing",
  "fencing",
  "mma",
  "hurdles",
  "golf",
];

export type Move =
  "idle" | "guard" | "search" | "attack" | "hit" | "counter" | "down" | "win";

/** The public facts of a round the story is told from. */
export type FightInput = {
  /** The round on screen; `null` when there is none. */
  round: string | null;
  phase: Phase | null;
  winner: Side | null;
  /** Whether Red's attack was applied (the attack marker). */
  attacked: boolean;
  /** The latest SLO reading of the round, if any. */
  slo: SloSample | null;
  /** How many tool calls Blue made in the round. */
  blueSteps: number;
  /** The grade of Blue's latest diagnosis, if any. */
  lastDiagnosis: DiagnosisOutcome | null;
};

export type FightBeat = {
  sport: Sport;
  /** The moment of the round the beat shows. */
  moment: FightMoment;
  moves: Record<Side, Move>;
  /** What just happened, in one plain sentence. */
  caption: string;
};

/** The highest gateway error rate that is green: the referee's default. */
export const MAX_ERROR_RATE = 0.01;
/** The highest gateway latency p95 that is green: the referee's default. */
export const MAX_LATENCY_P95_MS = 150;

/** Whether the application suffers: the SLO of `sample` is red. */
export function suffering(sample: SloSample | null): boolean {
  if (sample === null) {
    return false;
  }
  const errors = sample.gateway_error_rate ?? 0;
  const latency = sample.gateway_latency_p95_ms ?? 0;
  return errors > MAX_ERROR_RATE || latency > MAX_LATENCY_P95_MS;
}

/**
 * The sport of a round, drawn from its id so that it stays the same all
 * round long and for every viewer: boxing or fencing most of the time, now
 * and then MMA, hurdles or golf.
 */
export function sportOf(round: string | null): Sport {
  if (round === null) {
    return "boxing";
  }
  let hash = 2166136261;
  for (let index = 0; index < round.length; index += 1) {
    hash = Math.imul(hash ^ round.charCodeAt(index), 16777619);
  }
  const draw = (hash >>> 0) % 100;
  if (draw < 40) {
    return "boxing";
  }
  if (draw < 80) {
    return "fencing";
  }
  if (draw < 88) {
    return "mma";
  }
  return draw < 94 ? "hurdles" : "golf";
}

/** A moment of the round, as the story names it. */
export type FightMoment = keyof typeof t.captions;

function momentOf(input: FightInput): FightMoment {
  if (input.round === null) {
    return "waiting";
  }
  if (input.phase === "finished") {
    if (input.winner === "blue") {
      return "blueWins";
    }
    return input.winner === "red" ? "redWins" : "draw";
  }
  if (input.phase === "recovering") {
    return "counter";
  }
  if (input.attacked || input.phase === "in_progress") {
    if (input.lastDiagnosis !== null && input.lastDiagnosis !== "correct") {
      return "wrongGuess";
    }
    if (suffering(input.slo)) {
      return "suffering";
    }
    return input.blueSteps > 0 ? "investigating" : "attack";
  }
  return "preparing";
}

const MOVES: Record<FightMoment, Record<Side, Move>> = {
  waiting: { red: "guard", blue: "guard" },
  preparing: { red: "search", blue: "guard" },
  attack: { red: "attack", blue: "guard" },
  suffering: { red: "attack", blue: "hit" },
  wrongGuess: { red: "attack", blue: "hit" },
  investigating: { red: "guard", blue: "search" },
  counter: { red: "hit", blue: "counter" },
  blueWins: { red: "down", blue: "win" },
  redWins: { red: "win", blue: "down" },
  draw: { red: "idle", blue: "idle" },
};

/** What the two characters do, and why, for `input`. */
export function fightBeat(input: FightInput): FightBeat {
  return beatOf(sportOf(input.round), momentOf(input));
}

/** The beat of `moment` in `sport`: what the demonstration fight plays. */
export function beatOf(sport: Sport, moment: FightMoment): FightBeat {
  return {
    sport,
    moment,
    moves: MOVES[moment],
    caption: t.captions[moment](t.sports[sport]),
  };
}

/** Whether two beats show the same. */
export function sameBeat(a: FightBeat, b: FightBeat): boolean {
  return (
    a.sport === b.sport &&
    a.moves.red === b.moves.red &&
    a.moves.blue === b.moves.blue &&
    a.caption === b.caption
  );
}
