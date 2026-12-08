/**
 * How a tool call is printed for spectators: a kind tag and a short command
 * (design/reference/03-live.dc.html: `promql <query>`, `k8s get pods -n
 * arena`, `logs tasks --tail 50`, `declare(...)`). Every screen that prints
 * a call uses it, so the same call reads the same everywhere.
 *
 * The arguments are JSON chosen by a model. The documented shape of each
 * tool is in docs/agent-api.md ("The tools and their arguments"); anything
 * else is printed raw, as the tool name followed by the arguments.
 */
import type { JsonValue, ToolName } from "../types/index.ts";
import { clip, singleLine } from "./text.ts";

/**
 * The kind tag of a call. The mockup has four, which name where an
 * observation reads from or that the call is the diagnosis: `promql`, `k8s`,
 * `logs`, `declare`. Two are added for what its sample round does not
 * contain: `action` for the four tools that change the cluster, and
 * `unknown` for a tool that does not exist.
 */
export type ToolTag =
  "promql" | "k8s" | "logs" | "action" | "declare" | "unknown";

const TAGS: ReadonlyMap<string, ToolTag> = new Map([
  ["promql", "promql"],
  ["pods", "k8s"],
  ["events", "k8s"],
  ["describe", "k8s"],
  ["rollout_history", "k8s"],
  ["logs", "logs"],
  ["restart", "action"],
  ["scale", "action"],
  ["rollback", "action"],
  ["set_memory_limit", "action"],
  ["declare", "declare"],
]);

/** The tag of `tool`; `unknown` for a name that is not in the catalogue. */
export function toolTag(tool: ToolName): ToolTag {
  return TAGS.get(tool) ?? "unknown";
}

/** Namespace of the target application: every tool reads or acts there. */
const NAMESPACE = "-n arena";

/** Longest command printed; a longer one ends with `…`. */
export const MAX_COMMAND_CHARS = 400;

type Args = Readonly<Record<string, JsonValue | undefined>>;

/** Thrown when the arguments do not have the documented shape of the tool. */
class UnexpectedArguments extends Error {}

function isArgs(value: unknown): value is Args {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** An optional argument: absent, `null`, or of the type `accepts` checks. */
function optional<T>(
  args: Args,
  name: string,
  accepts: (value: unknown) => value is T,
): T | undefined {
  const value = Object.hasOwn(args, name) ? args[name] : undefined;
  if (value === undefined || value === null) {
    return undefined;
  }
  if (!accepts(value)) {
    throw new UnexpectedArguments(name);
  }
  return value;
}

function required<T>(
  args: Args,
  name: string,
  accepts: (value: unknown) => value is T,
): T {
  const value = optional(args, name, accepts);
  if (value === undefined) {
    throw new UnexpectedArguments(name);
  }
  return value;
}

const isText = (value: unknown): value is string =>
  typeof value === "string" && value.trim() !== "";
const isInteger = (value: unknown): value is number =>
  Number.isSafeInteger(value);
const isBoolean = (value: unknown): value is boolean =>
  typeof value === "boolean";

/** A value as one word of the command, quoted unless it is a plain name. */
function word(value: string): string {
  return /^[\w.:/@-]+$/.test(value) ? value : JSON.stringify(value);
}

function compactJson(value: unknown): string {
  try {
    return JSON.stringify(value) ?? "";
  } catch {
    return "";
  }
}

/** The call as it was sent: the tool name, then its arguments as JSON. */
function raw(tool: string, args: unknown): string {
  const json = compactJson(args);
  const name = word(String(tool));
  return json === "" || json === "{}" ? name : `${name} ${json}`;
}

function scoped(command: string, args: Args): string {
  const service = optional(args, "service", isText);
  return service === undefined
    ? command
    : `${command} --service ${word(service)}`;
}

const FORMATS: ReadonlyMap<string, (args: Args) => string> = new Map([
  // Line breaks and indentation of a query carry no meaning.
  [
    "promql",
    (args) => required(args, "query", isText).trim().replace(/\s+/g, " "),
  ],
  ["pods", (args) => scoped(`get pods ${NAMESPACE}`, args)],
  ["events", (args) => scoped(`get events ${NAMESPACE}`, args)],
  [
    "logs",
    (args) => {
      const parts = [word(required(args, "service", isText))];
      const pod = optional(args, "pod", isText);
      const lines = optional(args, "lines", isInteger);
      if (pod !== undefined) {
        parts.push(`--pod ${word(pod)}`);
      }
      if (lines !== undefined) {
        parts.push(`--tail ${lines}`);
      }
      if (optional(args, "previous", isBoolean) === true) {
        parts.push("--previous");
      }
      return parts.join(" ");
    },
  ],
  [
    "describe",
    (args) => {
      const kind = word(required(args, "kind", isText));
      const name = word(required(args, "name", isText));
      return `describe ${kind} ${name} ${NAMESPACE}`;
    },
  ],
  [
    "rollout_history",
    (args) =>
      // A service is also the name of its deployment.
      `rollout history deployment/${word(required(args, "service", isText))} ${NAMESPACE}`,
  ],
  ["restart", (args) => `restart ${word(required(args, "service", isText))}`],
  [
    "scale",
    (args) =>
      `scale ${word(required(args, "service", isText))} --replicas ${required(args, "replicas", isInteger)}`,
  ],
  ["rollback", (args) => `rollback ${word(required(args, "service", isText))}`],
  [
    "set_memory_limit",
    (args) =>
      // `limit_mib` is in mebibytes: `Mi` in Kubernetes notation.
      `set_memory_limit ${word(required(args, "service", isText))} --limit ${required(args, "limit_mib", isInteger)}Mi`,
  ],
  [
    "declare",
    (args) =>
      `declare(service=${word(required(args, "service", isText))}, kind=${word(required(args, "kind", isText))})`,
  ],
]);

/**
 * The call as one line of text, at most {@link MAX_COMMAND_CHARS} long.
 *
 * | Tool | Command |
 * | --- | --- |
 * | `promql` | `<query>` |
 * | `pods` | `get pods -n arena [--service <service>]` |
 * | `events` | `get events -n arena [--service <service>]` |
 * | `describe` | `describe <kind> <name> -n arena` |
 * | `rollout_history` | `rollout history deployment/<service> -n arena` |
 * | `logs` | `<service> [--pod <pod>] [--tail <lines>] [--previous]` |
 * | `restart` | `restart <service>` |
 * | `scale` | `scale <service> --replicas <replicas>` |
 * | `rollback` | `rollback <service>` |
 * | `set_memory_limit` | `set_memory_limit <service> --limit <limit_mib>Mi` |
 * | `declare` | `declare(service=<service>, kind=<kind>)` |
 *
 * The tag printed before it (`toolTag`) completes the first six. Arguments
 * the tool does not document are left out, as the referee ignores them. A
 * tool that does not exist, a missing required argument or a value of the
 * wrong type give the raw call instead: `exec {"cmd":"id"}`.
 *
 * Never throws, whatever `args` holds. Values are quoted unless they are
 * plain names, and invisible characters are shown as escape sequences.
 */
export function formatCommand(tool: ToolName, args: unknown): string {
  const format = FORMATS.get(tool);
  let command: string;
  try {
    command =
      format !== undefined && isArgs(args) ? format(args) : raw(tool, args);
  } catch {
    // Not the documented shape of the tool.
    command = raw(tool, args);
  }
  return clip(singleLine(command), MAX_COMMAND_CHARS);
}
