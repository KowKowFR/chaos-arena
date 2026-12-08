/**
 * The current rate of the screen, in tokens per second, and its sparkline.
 *
 * The contract leaves the rate to the UI ("derived from `recent_calls` and
 * from the stream", its window not decided: docs/read-api.md, open point
 * 25). The rule chosen here:
 *
 * - **Rate**: the tokens of the calls of the period received during the
 *   last {@link RATE_WINDOW_MS} (one minute), divided by its 60 seconds. A
 *   minute holds a few calls of each agent, so the figure does not jump
 *   from zero to thousands with every call, and it falls back to zero a
 *   minute after the last one.
 * - **Sparkline**: the same calls in {@link SPARK_BARS} bars of
 *   {@link SPARK_BAR_MS} (the last two minutes), aligned on the clock so
 *   that the bars move one step to the left every five seconds.
 * - **Calls**: the `recent_calls` of the report, with the calls the stream
 *   delivered since (`useUsageWithLive`): at most the 20 latest of the
 *   period. Twenty calls in a minute would be more than both agents make;
 *   past that the rate would read low.
 * - **Now**: on the referee's clock, which stamps the calls. The report
 *   says what time it was there when it was computed (`generated_at`); the
 *   time that went by on this browser since it was received is added to it.
 *   A call stamped after that estimate counts as just received.
 */
import { useSyncExternalStore } from "react";
import type { UsageCall } from "../../types/index.ts";
import { tokensOf } from "./format.ts";

/** The rate counts the tokens received over the last minute. */
export const RATE_WINDOW_MS = 60_000;

/** Number of bars of the sparkline, as the mockup. */
export const SPARK_BARS = 24;

/** Time covered by one bar. */
export const SPARK_BAR_MS = 5_000;

/** Height of a bar with tokens, from the smallest to the largest, in px. */
export const SPARK_MIN_PX = 6;
export const SPARK_MAX_PX = 18;

/** Height of a bar without any token: a trace of the axis. */
export const SPARK_EMPTY_PX = 2;

/** How often the rate and the sparkline are brought up to date. */
export const RATE_TICK_MS = 1_000;

/**
 * The time on the referee's clock: `generatedAt`, the report's own stamp,
 * plus the local time elapsed since the report was received.
 *
 * @param receivedAt When the report was received (`Date.now()` clock).
 * @param wallNow The local time now (`Date.now()` clock).
 */
export function refereeNow(
  generatedAt: string,
  receivedAt: number,
  wallNow: number,
): number {
  return Date.parse(generatedAt) + Math.max(0, wallNow - receivedAt);
}

/** Tokens per second of `calls` over the {@link RATE_WINDOW_MS} before `now`. */
export function currentRate(calls: readonly UsageCall[], now: number): number {
  const from = now - RATE_WINDOW_MS;
  let tokens = 0;
  for (const call of calls) {
    if (Date.parse(call.at) > from) {
      tokens += tokensOf(call.usage);
    }
  }
  return tokens / (RATE_WINDOW_MS / 1000);
}

/**
 * The tokens of `calls` in each bar of the sparkline, oldest first. The last
 * bar is the {@link SPARK_BAR_MS} slice of the clock that holds `now`.
 */
export function sparkline(calls: readonly UsageCall[], now: number): number[] {
  const last = Math.floor(now / SPARK_BAR_MS) * SPARK_BAR_MS;
  const first = last - (SPARK_BARS - 1) * SPARK_BAR_MS;
  const bars = Array.from({ length: SPARK_BARS }, () => 0);
  for (const call of calls) {
    const at = Date.parse(call.at);
    if (at >= first) {
      const index = Math.min(
        SPARK_BARS - 1,
        Math.floor((at - first) / SPARK_BAR_MS),
      );
      bars[index] += tokensOf(call.usage);
    }
  }
  return bars;
}

/**
 * The height of each bar in px: {@link SPARK_MIN_PX} to {@link SPARK_MAX_PX}
 * in proportion to the fullest bar, {@link SPARK_EMPTY_PX} without tokens.
 */
export function barHeights(bars: readonly number[]): number[] {
  const max = Math.max(0, ...bars);
  return bars.map((tokens) =>
    tokens <= 0 || max <= 0
      ? SPARK_EMPTY_PX
      : SPARK_MIN_PX + ((SPARK_MAX_PX - SPARK_MIN_PX) * tokens) / max,
  );
}

// The local clock, read once per tick for every component that follows it,
// so that rendering stays a pure function of what was read.
let wallNow = Date.now();
let timer: number | undefined;
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (timer === undefined) {
    wallNow = Date.now();
    timer = window.setInterval(() => {
      wallNow = Date.now();
      listeners.forEach((notify) => notify());
    }, RATE_TICK_MS);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      window.clearInterval(timer);
      timer = undefined;
    }
  };
}

function readWallNow(): number {
  return wallNow;
}

const noSubscription = () => () => {};

/**
 * `Date.now()`, refreshed every {@link RATE_TICK_MS} while `running`. No
 * timer exists while nothing runs; the value then stays where it was.
 */
export function useWallClock(running: boolean): number {
  return useSyncExternalStore(
    running ? subscribe : noSubscription,
    readWallNow,
    readWallNow,
  );
}
