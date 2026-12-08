/**
 * How far the server rack of the arena leans towards the side that leads on
 * points.
 *
 * # Which score
 *
 * The tournament total (`score.updated`, `tournament`): the big numbers of
 * the agent cards. It is what "leads on points" means to a spectator, it
 * moves live with every `score.updated` of the round, and it keeps its
 * meaning from one round to the next. The points of the round would start
 * again from 0–0 at every round, so the rack would fall back to neutral
 * while the scoreboard says one side is far ahead.
 *
 * # From two scores to a mix
 *
 * 1. {@link scoreLead}: the gap as a share of the points scored, from −1
 *    (all of them Red's) to +1 (all Blue's). A share, not a number of
 *    points, because the total grows all tournament long: 100 points ahead
 *    after two rounds is a rout, after twenty it is a close match. Below
 *    {@link LEAD_FLOOR} points scored in all, the gap is measured against
 *    that floor instead, so the first points of a tournament tint the rack
 *    without swinging it to one color.
 * 2. {@link leadMix}: that share times {@link LEAD_GAIN}, on an ease-out
 *    curve, so that a small lead already shows and a large one saturates:
 *    13 % of the points ahead (538 to 412) lights the rack about half way to
 *    the leader's color, 40 % ahead (700 to 300) nearly all the way, two
 *    thirds ahead or more all the way.
 * 3. The scene then eases the color it shows towards that mix over time
 *    ({@link settle}), unless the user asked for less motion.
 */
import type { Score, Side } from "../../../types/index.ts";

/**
 * Points scored in all below which the gap is measured against this floor:
 * three rounds' worth, a round handing out about 100 points.
 */
export const LEAD_FLOOR = 300;

/** How much the share of the lead is amplified before the curve. */
export const LEAD_GAIN = 1.5;

/**
 * Time constant of the color easing, in milliseconds: the shown mix covers
 * about 63 % of the way to a new target in that time, 95 % in three times
 * that.
 */
export const LEAD_EASING_MS = 450;

/**
 * The lead as a signed share of the points: −1 when every point is Red's,
 * +1 when every point is Blue's, 0 when level or without a score. Scores can
 * be negative (penalties): the share is taken of their absolute values, so
 * it stays within [−1, 1].
 */
export function scoreLead(score: Score | null): number {
  if (score === null) {
    return 0;
  }
  const gap = score.blue - score.red;
  const scale = Math.max(
    Math.abs(score.blue) + Math.abs(score.red),
    LEAD_FLOOR,
  );
  return gap / scale;
}

/**
 * How far the rack's lights go from neutral towards the leader, signed as
 * the lead: an ease-out cubic of its size times {@link LEAD_GAIN}, from 0
 * (neutral) to ±1 (the leader's color).
 */
export function leadMix(lead: number): number {
  const amount = Math.min(1, Math.abs(lead) * LEAD_GAIN);
  const eased = 1 - (1 - amount) ** 3;
  return lead < 0 ? -eased : eased;
}

/** The side ahead on points, or `null` when level or without a score. */
export function leaderOf(score: Score | null): Side | null {
  if (score === null || score.red === score.blue) {
    return null;
  }
  return score.blue > score.red ? "blue" : "red";
}

/**
 * `current` moved towards `target` for `elapsedMs`, with an exponential
 * ease-out of time constant `timeMs`. Snaps onto the target once within
 * `1e-3` of it, so an animation can tell it is over.
 */
export function settle(
  current: number,
  target: number,
  elapsedMs: number,
  timeMs: number = LEAD_EASING_MS,
): number {
  if (timeMs <= 0 || elapsedMs <= 0) {
    return timeMs <= 0 ? target : current;
  }
  const next = target + (current - target) * Math.exp(-elapsedMs / timeMs);
  return Math.abs(next - target) < 1e-3 ? target : next;
}
