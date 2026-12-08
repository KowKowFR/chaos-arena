/** Words of the terminal for values of the stream, with a safe fallback. */
import { clip, singleLine } from "../../../format/text.ts";
import { messages } from "../../../i18n/index.ts";

const t = messages.live.searches;

/** Longest free text of the stream printed on one line. */
const MAX_INLINE_CHARS = 300;

/** A value of the stream as one line of plain text. */
export function inline(value: unknown, max = MAX_INLINE_CHARS): string {
  return clip(singleLine(String(value ?? "")), max);
}

/** A snake_case name this build has no label for, readable all the same. */
function fromSnakeCase(name: unknown): string {
  return inline(name, 60).replaceAll("_", " ");
}

function lookup(labels: Readonly<Record<string, string>>, key: unknown) {
  return typeof key === "string" && Object.hasOwn(labels, key)
    ? labels[key]
    : fromSnakeCase(key);
}

/** Why the referee refused a call: "out of bounds", "tool not allowed"... */
export function reasonLabel(reason: unknown): string {
  return lookup(t.reasons, reason);
}

/** The grade of a diagnosis: "correct", "partial" or "wrong". */
export function gradeLabel(outcome: unknown): string {
  return lookup(t.grades, outcome);
}

/** The fault Blue declared: "Network latency", "Pod killed"... */
export function faultLabel(kind: unknown): string {
  return lookup(messages.live.faults, kind);
}

/** "2 attempts left", "1 attempt left", "no attempt left". */
export function attemptsLeftLabel(left: unknown): string {
  return t.attemptsLeft(typeof left === "number" && left > 0 ? left : 0);
}
