/**
 * The demonstration fight of the Home page: a scripted round that loops,
 * one sport after the other, so a newcomer sees what a match looks like
 * without a match being played.
 */
import {
  beatOf,
  type FightBeat,
  type FightMoment,
  type Sport,
} from "./story.ts";

/** How long each moment of the demonstration lasts. */
export const DEMO_STEP_MS = 3200;

/** The sports in the order the demonstration shows them. */
const SPORTS: readonly Sport[] = [
  "boxing",
  "fencing",
  "mma",
  "hurdles",
  "golf",
];

/** One round: Red attacks, Blue suffers, looks, strikes back and wins. */
const BLUE_ROUND: readonly FightMoment[] = [
  "preparing",
  "attack",
  "suffering",
  "investigating",
  "counter",
  "blueWins",
];

/** Every other round, Blue guesses wrong and Red wins. */
const RED_ROUND: readonly FightMoment[] = [
  "preparing",
  "attack",
  "investigating",
  "wrongGuess",
  "suffering",
  "redWins",
];

/** The beat of the demonstration at step `step` (0, 1, 2...). */
export function demoBeat(step: number): FightBeat {
  const round = Math.floor(step / BLUE_ROUND.length);
  const sport = SPORTS[round % SPORTS.length] ?? "boxing";
  const moments = round % 2 === 0 ? BLUE_ROUND : RED_ROUND;
  const moment = moments[step % moments.length] ?? "preparing";
  return beatOf(sport, moment);
}
