/**
 * The demonstration fight of the Home page: a scripted round that loops,
 * one sport after the other, so a newcomer sees what a match looks like
 * without a match being played.
 */
import type { BodyInput } from "./body.ts";
import type { Attack } from "../types/index.ts";
import { callouts, type Callouts } from "./callouts.ts";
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

/** The attack of the demonstration, named once its round is over. */
const DEMO_ATTACK: Attack = {
  kind: "network_latency",
  target: "tasks",
  intensity: 2000,
  justification: "",
};

/** The bubbles of the demonstration at step `step`. */
export function demoCallouts(step: number): Callouts {
  const beat = demoBeat(step);
  const over = beat.moment === "blueWins" || beat.moment === "redWins";
  return callouts({
    moment: beat.moment,
    slo: {
      gateway_error_rate: 0.1,
      gateway_latency_p95_ms: 2200,
      service_latency_p95_ms: {},
    },
    lastCall:
      beat.moment === "attack"
        ? null
        : { tool: "logs", service: "tasks", refused: false },
    lastDiagnosis: beat.moment === "wrongGuess" ? "wrong" : null,
    revealed: over ? DEMO_ATTACK : null,
  });
}

/** The facts of the demo round at `step`, for the human-body view. */
export function demoBody(step: number): BodyInput {
  const beat = demoBeat(step);
  const over = beat.moment === "blueWins" || beat.moment === "redWins";
  const calm =
    beat.moment === "waiting" ||
    beat.moment === "preparing" ||
    beat.moment === "attack";
  return {
    slo: {
      gateway_error_rate: calm || over ? 0 : 0.1,
      gateway_latency_p95_ms: calm || over ? 120 : 2200,
      service_latency_p95_ms: {},
    },
    lastCall: calm ? null : { tool: "logs", service: "tasks", refused: false },
    lastDiagnosis: beat.moment === "wrongGuess" ? "wrong" : null,
    revealed: over ? DEMO_ATTACK : null,
  };
}
