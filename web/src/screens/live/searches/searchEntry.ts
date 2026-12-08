/**
 * One line of the terminal: a tool call of Blue joined with what followed
 * it. The live store keeps the call and, once received, its result
 * (`ToolCallLive`); this turns the pair into what the terminal prints.
 */
import {
  formatCommand,
  toolTag,
  type ToolTag,
} from "../../../format/command.ts";
import { multiLine } from "../../../format/text.ts";
import type { ToolCallLive } from "../../../live/index.ts";
import type { GradedDiagnosis } from "../../../types/index.ts";
import { formatClock, parseTime } from "../clock/roundClock.ts";
import { inline } from "./labels.ts";

/**
 * What followed a call:
 * - `pending`: allowed, its result has not been received yet;
 * - `missing`: allowed, and the round ended without its result (it was lost
 *   in a gap of the stream, or the round was cut short);
 * - `refused`: the referee refused it, so nothing ran and no result exists;
 * - `ok`: it ran and returned `output`;
 * - `error`: it was allowed but failed to run; `output` says why;
 * - `graded`: it was a declaration, graded by the referee.
 */
export type SearchOutcome =
  | { status: "pending" }
  | { status: "missing" }
  | { status: "refused"; reason: string; message: string }
  | { status: "ok"; output: string }
  | { status: "error"; output: string }
  | { status: "graded"; graded: GradedDiagnosis; output: string };

export type SearchEntry = {
  /** `seq` of the call: the key of the line. */
  seq: number;
  /** When the referee ruled on the call, as the stream gave it. */
  at: string;
  /** The same on the round clock, `mm:ss`; `null` when it is not known. */
  clock: string | null;
  tag: ToolTag;
  command: string;
  outcome: SearchOutcome;
};

/**
 * `at` on the round clock: the time between the opening of the round and
 * the event, both read on the referee's clock. `null` when the round has no
 * known start or `at` is not a date.
 */
export function entryClock(
  at: string,
  openedAtMs: number | null,
): string | null {
  const ms = parseTime(at);
  if (ms === null || openedAtMs === null) {
    return null;
  }
  return formatClock(Math.max(0, Math.floor((ms - openedAtMs) / 1000)));
}

/** What followed the call of `entry`; `roundOver` settles a pending one. */
export function searchOutcome(
  entry: ToolCallLive,
  roundOver: boolean,
): SearchOutcome {
  const { verdict } = entry.call;
  if (verdict.status === "refused") {
    return {
      status: "refused",
      reason: verdict.reason,
      message: inline(verdict.message),
    };
  }
  const { result } = entry;
  if (result === null) {
    return { status: roundOver ? "missing" : "pending" };
  }
  // The referee truncates outputs to 2,000 characters; nothing longer is
  // expected, and nothing is cut here.
  const output = multiLine(String(result.output ?? "")).trimEnd();
  if (result.is_error) {
    return { status: "error", output };
  }
  if (result.diagnosis !== null && result.diagnosis !== undefined) {
    return { status: "graded", graded: result.diagnosis, output };
  }
  return { status: "ok", output };
}

/** The line of the terminal for `entry`. */
export function searchEntry(
  entry: ToolCallLive,
  openedAtMs: number | null,
  roundOver: boolean,
): SearchEntry {
  return {
    seq: entry.seq,
    at: entry.at,
    clock: entryClock(entry.at, openedAtMs),
    tag: toolTag(entry.call.tool),
    command: formatCommand(entry.call.tool, entry.call.args),
    outcome: searchOutcome(entry, roundOver),
  };
}
