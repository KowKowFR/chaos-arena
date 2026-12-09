/**
 * The title of a step: the heading of the step card and the name of its
 * pill (design/reference/05-replay.dc.html).
 *
 * The log has no title for a step (docs/read-api.md, open point 19), and
 * the mockup's titles are editorial ("Wrong track"), which nothing in the
 * log supports. The title only names what the step is, from the step
 * itself: Red's attack, the tool and its target, how the round ended.
 */
import { messages } from "../../i18n/index.ts";
import type { RoundStep } from "../../types/index.ts";
import { faultLabel, outcomeLabel, plain } from "./labels.ts";
import { gradedDiagnosis } from "./steps.ts";

const t = messages.replay.titles;

type Json = Readonly<Record<string, unknown>>;

function objectOf(value: unknown): Json {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Json)
    : {};
}

/** A field of `object` when it is text that is not blank, made plain. */
function textOf(object: Json, name: string): string | null {
  const value = Object.hasOwn(object, name) ? object[name] : undefined;
  return typeof value === "string" && value.trim() !== ""
    ? plain(value.trim())
    : null;
}

function about(label: string, target: string | null): string {
  return target === null ? label : t.about(label, target);
}

/** Tools whose target is the `service` argument, with their label. */
const ON_A_SERVICE: ReadonlyMap<string, string> = new Map([
  ["pods", t.pods],
  ["logs", t.logs],
  ["events", t.events],
  ["rollout_history", t.rolloutHistory],
  ["restart", t.restart],
  ["scale", t.scale],
  ["rollback", t.rollback],
  ["set_memory_limit", t.memoryLimit],
]);

/** "Diagnosis 2 · Network latency on tasks", from the grade if there is one. */
function diagnosisTitle(args: Json, result: unknown): string {
  const graded = gradedDiagnosis(result);
  const attempt = graded?.attempt;
  const label =
    typeof attempt === "number" && Number.isSafeInteger(attempt) && attempt > 0
      ? t.diagnosisAttempt(attempt)
      : t.diagnosis;
  // What the referee graded, or else what Blue sent.
  const declared = graded === null ? args : objectOf(graded.diagnosis);
  const kind = textOf(declared, "kind");
  const service = textOf(declared, "service");
  return kind === null || service === null
    ? label
    : about(label, t.diagnosed(faultLabel(kind), service));
}

function callTitle(tool: string, rawArgs: unknown, result: unknown): string {
  const args = objectOf(rawArgs);
  const onService = ON_A_SERVICE.get(tool);
  if (onService !== undefined) {
    return about(onService, textOf(args, "service"));
  }
  switch (tool) {
    case "promql":
      return t.promql;
    case "describe": {
      const name = textOf(args, "name");
      const kind = textOf(args, "kind");
      return about(
        t.describe,
        name === null || kind === null ? name : t.described(kind, name),
      );
    }
    case "declare":
      return diagnosisTitle(args, result);
    default:
      return t.unknownTool(plain(tool));
  }
}

/**
 * The title of `step`, in a few words:
 *
 * | Step | Title |
 * | --- | --- |
 * | `attack` | `Attack · Packet loss on notifier`, or with ` + HTTP errors on tasks` for a combined attack |
 * | `tool_call`, `promql` | `Prometheus query` |
 * | `tool_call` on a service | `Logs · tasks`, `Restart · tasks`, `Pods` (no service) |
 * | `tool_call`, `describe` | `Description · pod tasks-7d9f` |
 * | `tool_call`, `declare` | `Diagnosis 2 · Network latency on tasks` |
 * | `tool_call`, another tool | `Unknown tool · exec` |
 * | `finished` | `Round finished · SLOs stayed red` |
 *
 * Values chosen by a model (a service, a name, a tool) are printed as plain
 * text on one line, clipped, and a missing or malformed one is left out.
 */
export function stepTitle(step: RoundStep): string {
  switch (step.type) {
    case "attack": {
      const attack = objectOf(step.attack);
      const kind = textOf(attack, "kind");
      const target = textOf(attack, "target");
      if (kind === null || target === null) {
        return t.attackUnknown;
      }
      // The second fault of a combined attack, when the log has a readable
      // one.
      const second = objectOf(attack.second);
      const secondKind = textOf(second, "kind");
      const secondTarget = textOf(second, "target");
      return secondKind === null || secondTarget === null
        ? t.attack(faultLabel(kind), target)
        : t.attackCombined(
            faultLabel(kind),
            target,
            faultLabel(secondKind),
            secondTarget,
          );
    }
    case "tool_call":
      return callTitle(step.call.tool, step.call.args, step.result);
    case "finished":
      return t.finished(outcomeLabel(step.outcome));
  }
}
