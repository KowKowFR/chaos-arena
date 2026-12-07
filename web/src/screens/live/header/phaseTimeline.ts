/**
 * The six segments of the phase timeline, derived from the five phases of a
 * round (`Phase`, crates/common/src/round.rs):
 *
 * | Segment       | Phase         |
 * | ------------- | ------------- |
 * | Calm          | `open`        |
 * | Attack        | `attack`      |
 * | Detection     | `in_progress` |
 * | Repair        | `in_progress` |
 * | Back to green | `recovering`  |
 * | Reveal        | `finished`    |
 *
 * The boundary between Detection and Repair is not a state of the round. It
 * is decided here, by {@link repairStarted}.
 */
import type { ToolCallLive } from "../../../live/index.ts";
import type { Phase } from "../../../types/index.ts";

export const SEGMENTS = [
  "calm",
  "attack",
  "detection",
  "repair",
  "recovery",
  "reveal",
] as const;

export type Segment = (typeof SEGMENTS)[number];

/**
 * Where a segment stands:
 * - `done`: the round went through it;
 * - `current`: the round is in it;
 * - `upcoming`: the round has not reached it;
 * - `skipped`: the round ended without going through it (a timeout);
 * - `unknown`: the round ended and the part of the stream that would tell
 *   was not received.
 */
export type SegmentState =
  "done" | "current" | "upcoming" | "skipped" | "unknown";

/** The tools with which Blue stops observing: its actions and its diagnosis. */
const REPAIR_TOOLS: ReadonlySet<string> = new Set([
  "restart",
  "scale",
  "rollback",
  "set_memory_limit",
  "declare",
]);

/**
 * Whether Blue has moved from Detection to Repair: `true` from its first
 * call, allowed by the referee, to a tool that is not an observation, that
 * is an action (`restart`, `scale`, `rollback`, `set_memory_limit`) or a
 * declaration (`declare`).
 *
 * Why this event: while Blue only reads (metrics, pods, logs, events), it is
 * still finding out what is wrong, and nothing in the stream says how far it
 * got. The first thing it does to the system, or the first diagnosis it
 * commits to, is the one observable moment where it starts fixing: an action
 * is a repair attempt, and a correct declaration is what makes the referee
 * lift the fault. A refused call changed nothing, so it does not count.
 *
 * This is the only place that knows the rule.
 */
export function repairStarted(blueCalls: readonly ToolCallLive[]): boolean {
  return blueCalls.some(
    ({ call }) =>
      call.verdict.status === "allowed" && REPAIR_TOOLS.has(call.tool),
  );
}

export type TimelineInput = {
  /** Current phase of the round; `null` when there is no round or no phase. */
  phase: Phase | null;
  /** The phases the stream reported, in any order. */
  entered: readonly Phase[];
  /** {@link repairStarted} for the round. */
  repairStarted: boolean;
  /** Whether part of the round was not received. */
  incomplete: boolean;
};

/** The phases a round goes through before `finished`, in order. */
const PLAYED: readonly Phase[] = [
  "open",
  "attack",
  "in_progress",
  "recovering",
];

/** The segment a round is in when it enters each phase. */
const FIRST_SEGMENT: Record<Phase, Segment> = {
  open: "calm",
  attack: "attack",
  in_progress: "detection",
  recovering: "recovery",
  finished: "reveal",
};

/** State of the six segments, in the order of {@link SEGMENTS}. */
export function timelineStates({
  phase,
  entered,
  repairStarted: repair,
  incomplete,
}: TimelineInput): SegmentState[] {
  if (phase === null) {
    return SEGMENTS.map(() => "upcoming");
  }

  if (phase !== "finished") {
    const index = SEGMENTS.indexOf(
      phase === "in_progress" && repair ? "repair" : FIRST_SEGMENT[phase],
    );
    // The phases come in order: everything before the current one happened.
    return SEGMENTS.map((_, position) =>
      position < index ? "done" : position === index ? "current" : "upcoming",
    );
  }

  // A round can jump to `finished` from any phase (a timeout). The furthest
  // phase it entered tells which segments it went through.
  const furthest = Math.max(...entered.map((name) => PLAYED.indexOf(name)));
  const reached = (name: Phase) => PLAYED.indexOf(name) <= furthest;
  const went: Record<Segment, boolean> = {
    calm: reached("open"),
    attack: reached("attack"),
    detection: reached("in_progress"),
    // Entering `recovering` takes a correct declaration, even when the call
    // itself was lost in a gap.
    repair: reached("recovering") || (reached("in_progress") && repair),
    recovery: reached("recovering"),
    reveal: true,
  };
  return SEGMENTS.map((segment) => {
    if (segment === "reveal") {
      return "current";
    }
    if (went[segment]) {
      return "done";
    }
    return incomplete ? "unknown" : "skipped";
  });
}
