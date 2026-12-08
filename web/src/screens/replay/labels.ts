/**
 * Words of the Replay screen for values of the round log, with a safe
 * fallback: a value this build has no label for is shown from its own
 * name, as plain text.
 */
import { clip, singleLine } from "../../format/text.ts";
import { messages } from "../../i18n/index.ts";

const t = messages.replay;

/** Longest value of the log printed inside a sentence or a title. */
export const MAX_VALUE_CHARS = 60;

/**
 * A value of the log as one line of plain text, at most `max` characters:
 * invisible characters are escaped and a longer text ends with `…`.
 */
export function plain(value: unknown, max = MAX_VALUE_CHARS): string {
  return clip(singleLine(String(value ?? "")), max);
}

/** A snake_case name this build has no label for, readable all the same. */
function fromSnakeCase(name: unknown): string {
  return plain(name).replaceAll("_", " ");
}

function lookup(labels: Readonly<Record<string, string>>, key: unknown) {
  return typeof key === "string" && Object.hasOwn(labels, key)
    ? labels[key]
    : fromSnakeCase(key);
}

/** "Packet loss", "Pod killed"... */
export function faultLabel(kind: unknown): string {
  return lookup(t.faults, kind);
}

/** How a round ended: "Back to green", "SLOs stayed red"... */
export function outcomeLabel(outcome: unknown): string {
  return lookup(t.outcomes, outcome);
}

/** Why the referee refused a call: "out of bounds", "tool not allowed"... */
export function reasonLabel(reason: unknown): string {
  return lookup(t.panel.reasons, reason);
}

/** The grade of a diagnosis: "correct", "partial" or "wrong". */
export function gradeLabel(grade: unknown): string {
  return lookup(t.panel.grades, grade);
}

/** "Red", "Blue" or "Referee". */
export function actorLabel(actor: unknown): string {
  return lookup(t.actors, actor);
}

/**
 * `mm:ss` on the round clock for `ms` milliseconds since the round opened,
 * in whole seconds; minutes go past 99 if they must.
 */
export function formatClock(ms: number): string {
  const seconds = Number.isFinite(ms) ? Math.max(0, Math.floor(ms / 1000)) : 0;
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return `${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`;
}
