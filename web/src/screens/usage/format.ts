/**
 * How the Usage screen writes its numbers, dates and durations. Counts and
 * amounts are the shared ones of `ui/format.ts`; these are the screen's own.
 *
 * Days and months are read in UTC, the time zone of the referee's buckets:
 * a `day` point is one UTC day and the month of the budget is the UTC
 * calendar month.
 */
import { locale, messages } from "../../i18n/index.ts";
import type { LlmUsage, Tournament } from "../../types/index.ts";

const t = messages.usage;

const COMPACT = new Intl.NumberFormat(locale, {
  notation: "compact",
  maximumSignificantDigits: 2,
});
const DAY = new Intl.DateTimeFormat(locale, {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const LONG_DAY = new Intl.DateTimeFormat(locale, {
  month: "long",
  day: "numeric",
  timeZone: "UTC",
});
const MONTH = new Intl.DateTimeFormat(locale, {
  month: "long",
  timeZone: "UTC",
});
const TIME = new Intl.DateTimeFormat(locale, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hourCycle: "h23",
  timeZone: "UTC",
});

/**
 * All the tokens of one call: input, output, cache writes and cache reads,
 * the `total_tokens` of the read API.
 */
export function tokensOf(usage: LlmUsage): number {
  return (
    usage.input_tokens +
    usage.output_tokens +
    usage.cache_creation_input_tokens +
    usage.cache_read_input_tokens
  );
}

/** "61K", "1.3M": two significant digits from a thousand, else the count. */
export function formatCompact(count: number): string {
  return count < 1000 ? String(Math.round(count)) : COMPACT.format(count);
}

/** A round number on two digits, as the mockups write it: "07". */
export function padNumber(value: number): string {
  return String(value).padStart(2, "0");
}

/** "Dec 7": the UTC day of an RFC 3339 instant. */
export function formatDay(at: string): string {
  return DAY.format(new Date(at));
}

/** "January 1": the UTC day of an instant, with the month in full. */
export function formatLongDay(at: string): string {
  return LONG_DAY.format(new Date(at));
}

/** "December": the UTC month of an instant. */
export function formatMonth(at: string): string {
  return MONTH.format(new Date(at));
}

/** "15:06:35 UTC": the time of an instant, on the referee's time zone. */
export function formatTime(at: string): string {
  return `${TIME.format(new Date(at))} UTC`;
}

/** "05:00": a duration in milliseconds on the round clock, mm:ss. */
export function formatRoundClock(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return `${padNumber(Math.floor(seconds / 60))}:${padNumber(seconds % 60)}`;
}

/**
 * The name of a tournament for people: its own name, or the day it was
 * created. The contract has no tournament number ("Tournament #04").
 */
export function tournamentName(
  tournament: Tournament,
  unnamed: (day: string) => string,
): string {
  return tournament.config.name ?? unnamed(formatDay(tournament.created_at));
}

/**
 * `part` as a whole percent of `whole`, for display. A share that is not
 * zero never reads 0: below half a percent it is `null`, which the screen
 * writes "<1%". `whole` of zero gives 0.
 */
export function wholePercent(part: number, whole: number): number | null {
  if (whole <= 0 || part <= 0) {
    return 0;
  }
  const percent = Math.round((part / whole) * 100);
  return percent === 0 ? null : percent;
}

/**
 * `part` as a whole percent of `whole`: "62%", "<1%" for a sliver that is
 * not zero, and above 100% when `part` exceeds `whole`.
 */
export function formatPercent(part: number, whole: number): string {
  const percent = wholePercent(part, whole);
  return percent === null ? t.lessThanOne : t.percent(percent);
}
