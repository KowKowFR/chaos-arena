/**
 * The steps of a round log, as the screen reads them (docs/read-api.md,
 * `GET /api/rounds/{id}/log`).
 *
 * The API layer checks the top level of the log only, so each step is
 * checked here before anything reads it. A step of a kind this build does
 * not know is skipped, as the contract asks, and so is a step that lacks a
 * field the screen needs: the screen shows what it can read rather than
 * failing on what it cannot. The step numbers of the screen count the steps
 * it shows.
 */
import type { RoundStep } from "../../types/index.ts";

/** A step the screen can show, with a key that follows it across refreshes. */
export type ReplayStep = RoundStep & {
  /**
   * Unique in the log and the same in every refresh of it. A running round
   * gains steps, and gains Red's when it finishes, so the position of a
   * step can change; its key does not.
   */
  key: string;
};

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNumber(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

const ACTORS: ReadonlySet<unknown> = new Set(["red", "blue", "referee"]);
const VERDICTS: ReadonlySet<unknown> = new Set(["allowed", "refused"]);

/** Whether `step` has what the screen reads for its `type`. */
function hasDetail(step: Json): boolean {
  switch (step.type) {
    case "attack":
      return isObject(step.attack);
    case "tool_call":
      return (
        isObject(step.call) &&
        typeof step.call.tool === "string" &&
        isObject(step.call.verdict) &&
        VERDICTS.has(step.call.verdict.status) &&
        (step.result === null || isObject(step.result)) &&
        typeof step.useless === "boolean"
      );
    case "finished":
      return typeof step.outcome === "string";
    default:
      // A kind of step added after this build.
      return false;
  }
}

/** Whether `value` is a step the screen can show. */
export function isReadableStep(value: unknown): value is RoundStep {
  return (
    isObject(value) &&
    typeof value.at === "string" &&
    isNumber(value.offset_ms) &&
    value.offset_ms >= 0 &&
    ACTORS.has(value.actor) &&
    typeof value.reasoning === "string" &&
    isObject(value.score) &&
    isNumber(value.score.red) &&
    isNumber(value.score.blue) &&
    hasDetail(value)
  );
}

/**
 * The graded diagnosis in the result of a call, when the call was a
 * diagnosis the referee graded; `null` otherwise, and for a grade that is
 * not readable.
 */
export function gradedDiagnosis(result: unknown): Json | null {
  if (!isObject(result) || !isObject(result.diagnosis)) {
    return null;
  }
  return typeof result.diagnosis.outcome === "string" ? result.diagnosis : null;
}

/** What tells a step from the others: its kind, its actor, its time, its call. */
function identity(step: RoundStep): string {
  const call = step.type === "tool_call" ? String(step.call.id) : "";
  return `${step.type}|${step.actor}|${step.at}|${call}`;
}

/**
 * The steps of `log.steps` the screen can show, in their order, each with
 * its key. Two steps that look the same are told apart by their order.
 */
export function readSteps(steps: readonly unknown[]): ReplayStep[] {
  const seen = new Map<string, number>();
  const readable: ReplayStep[] = [];
  for (const step of steps) {
    if (!isReadableStep(step)) {
      continue;
    }
    const base = identity(step);
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    readable.push({ ...step, key: `${base}#${count}` });
  }
  return readable;
}
