/**
 * What the arena shows, as one plain object: the only thing the 3D scene and
 * its still picture receive.
 *
 * Built from public facts only (`ArenaInput`): the phase, the winner,
 * whether Red's attack landed, the tournament total and whether each side
 * is active. Red's answer sheet and Red's reasoning are not inputs, so they
 * cannot reach the scene, its props or its text alternative, before or after
 * the round is over.
 */
import { messages } from "../../../i18n/index.ts";
import type { Phase, RoundId, Score, Side } from "../../../types/index.ts";
import { leaderOf, leadMix, scoreLead } from "./lead.ts";
import { heroPose, type HeroPose } from "./pose.ts";

const t = messages.live.arena;

/**
 * The beacon on top of the rack:
 * - `none`: no round, or the stream is not current;
 * - `healthy`: no fault, before the attack lands and once the round is over;
 * - `fault`: the attack landed, and it has not been found yet;
 * - `recovering`: the fault was found, the service is getting back to green.
 */
export type Health = "none" | "healthy" | "fault" | "recovering";

export type ArenaView = {
  /** The round on screen: a new id is a new round. */
  round: RoundId | null;
  phase: Phase | null;
  poses: Record<Side, HeroPose>;
  /** How far the rack's lights lean to the leader (`leadMix`): −1 to +1. */
  mix: number;
  leader: Side | null;
  /** The tournament total, for the text alternative. */
  points: Score | null;
  health: Health;
};

/** The public facts the view is built from. */
export type ArenaInput = {
  /** Stream open, or the sample round playing in the browser. */
  live: boolean;
  round: RoundId | null;
  phase: Phase | null;
  winner: Side | null;
  /** Whether Red's attack was applied: known as soon as it happens. */
  attacked: boolean;
  /** Running total of the tournament (`score.updated`). */
  points: Score | null;
  /** Whether something of each side arrived a moment ago (`activity.ts`). */
  active: Record<Side, boolean>;
  /** Whether anything was received from each side in the round. */
  started: Record<Side, boolean>;
};

function healthOf(input: ArenaInput): Health {
  if (!input.live || input.round === null) {
    return "none";
  }
  if (input.phase === "finished") {
    return "healthy";
  }
  if (input.phase === "recovering") {
    return "recovering";
  }
  // `in_progress` means the fault is active, even when the event that said
  // the attack was applied was lost.
  return input.attacked || input.phase === "in_progress" ? "fault" : "healthy";
}

/** The view for `input`. */
export function arenaView(input: ArenaInput): ArenaView {
  const pose = (side: Side) =>
    heroPose({
      side,
      live: input.live,
      hasRound: input.round !== null,
      phase: input.phase,
      winner: input.winner,
      attacked: input.attacked,
      active: input.active[side],
      started: input.started[side],
    });
  return {
    round: input.round,
    phase: input.phase,
    poses: { red: pose("red"), blue: pose("blue") },
    mix: leadMix(scoreLead(input.points)),
    leader: leaderOf(input.points),
    points: input.points,
    health: healthOf(input),
  };
}

/** Whether two views show the same: the scene updates only when they differ. */
export function sameView(a: ArenaView, b: ArenaView): boolean {
  return (
    a.round === b.round &&
    a.phase === b.phase &&
    a.poses.red === b.poses.red &&
    a.poses.blue === b.poses.blue &&
    a.mix === b.mix &&
    a.leader === b.leader &&
    a.points?.red === b.points?.red &&
    a.points?.blue === b.points?.blue &&
    a.health === b.health
  );
}

/** One-off reactions of the scene to a change of view. */
export type ArenaReactions = {
  /** The attack just landed in the round on screen: the rack flashes. */
  attack: boolean;
  /** Another round is on screen: transient effects stop. */
  newRound: boolean;
};

/**
 * What happened between `previous` and `next`. Nothing happens on the first
 * view of a page: a page opened in the middle of a round does not replay
 * what it missed.
 */
export function arenaReactions(
  previous: ArenaView | null,
  next: ArenaView,
): ArenaReactions {
  if (previous === null) {
    return { attack: false, newRound: false };
  }
  const sameRound = previous.round === next.round;
  return {
    attack:
      sameRound && previous.health === "healthy" && next.health === "fault",
    newRound: !sameRound,
  };
}

function leadSentence(view: ArenaView): string {
  const points = view.points;
  if (points === null) {
    return t.summary.noScore;
  }
  if (view.leader === null) {
    return t.summary.level(points.red);
  }
  const other = view.leader === "red" ? "blue" : "red";
  return t.summary.leads(
    t.sides[view.leader],
    points[view.leader],
    points[other],
    t.colors[view.leader],
  );
}

/**
 * What the scene shows, in words, for its text alternative: who leads and
 * how the rack looks, what each hacker does, and the beacon.
 */
export function describeArena(view: ArenaView): string {
  const sentences = [view.round === null ? t.summary.noRound : ""];
  sentences.push(leadSentence(view));
  if (view.round !== null) {
    for (const side of ["red", "blue"] as const) {
      sentences.push(t.summary.poses[view.poses[side]](t.sides[side]));
    }
  }
  sentences.push(t.summary.health[view.health]);
  return sentences.filter((sentence) => sentence !== "").join(" ");
}
