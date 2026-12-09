/**
 * The numbers under the terminal of an agent card: what is counted, and how
 * it is written.
 */
import { locale, messages } from "../../../i18n/index.ts";
import type { ToolCallLive, UsageTotals } from "../../../live/index.ts";

const t = messages.live.agents.stats;

/**
 * Everything the model read: the three input counts of `llm.usage` do not
 * overlap, `inputTokens` alone leaves out what went through the prompt
 * cache.
 */
export function totalInputTokens(usage: UsageTotals): number {
  return (
    usage.inputTokens +
    usage.cacheCreationInputTokens +
    usage.cacheReadInputTokens
  );
}

/**
 * The tools that change the system. The stream names the tool of a call but
 * not its category, so the list of the referee is repeated here.
 */
const ACTION_TOOLS: ReadonlySet<string> = new Set([
  "restart",
  "scale",
  "rollback",
  "set_memory_limit",
]);

/**
 * Actions the referee allowed: what it counts against the limit of four. A
 * refused action does not use one.
 */
export function countActions(calls: readonly ToolCallLive[]): number {
  return calls.filter(
    ({ call }) =>
      call.verdict.status === "allowed" && ACTION_TOOLS.has(call.tool),
  ).length;
}

const COUNT = new Intl.NumberFormat(locale);
const ONE_DECIMAL = new Intl.NumberFormat(locale, {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

/** `12,345`. */
export function formatCount(value: number): string {
  return COUNT.format(value);
}

/** `3.1 s` under a minute, `1 min 05 s` from there. */
export function formatDuration(ms: number): string {
  const tenths = Math.round(ms / 100);
  if (tenths < 600) {
    return t.seconds(ONE_DECIMAL.format(tenths / 10));
  }
  const seconds = Math.round(ms / 1000);
  return t.minutes(
    Math.floor(seconds / 60),
    String(seconds % 60).padStart(2, "0"),
  );
}
