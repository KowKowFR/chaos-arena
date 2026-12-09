/**
 * How the Results screen writes its numbers. Every number it shows is a
 * count, a whole percent or a duration in milliseconds from the read API.
 */
import { locale, messages } from "../../i18n/index.ts";

const t = messages.results;

const COUNT = new Intl.NumberFormat(locale);

/** `3,420`. Zero is never written `-0`. */
export function formatCount(value: number): string {
  return COUNT.format(value === 0 ? 0 : value);
}

/** `82%`, from a whole percent. */
export function formatPercent(percent: number): string {
  return t.percent(formatCount(percent));
}

function wholeSeconds(ms: number): number {
  return Math.max(0, Math.round(ms / 1000));
}

/** `41 s` under a minute, `2 min 48 s` from there, in whole seconds. */
export function formatDuration(ms: number): string {
  const seconds = wholeSeconds(ms);
  if (seconds < 60) {
    return t.seconds(seconds);
  }
  return t.minutes(
    Math.floor(seconds / 60),
    String(seconds % 60).padStart(2, "0"),
  );
}

/** `2:48`: minutes and seconds, as the MTTR column of the table writes it. */
export function formatClock(ms: number): string {
  const seconds = wholeSeconds(ms);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}
