/**
 * Frame and scales of the latency chart.
 *
 * The frame is the one of the mockup (design/reference/03-live.dc.html): a
 * 640 × 170 viewBox with a grid line at every quarter of its height. The
 * two scales are chosen so that a sample, once placed, does not move:
 *
 * - LATENCY is logarithmic over a fixed range, 1 ms to 10 s. The range is
 *   the one of the histogram behind the p95 (docs/observability.md: buckets
 *   from 5 ms to 10 s), so no value falls outside it, and its four decades
 *   put the grid lines of the mockup on 10 ms, 100 ms and 1 s. A calm
 *   gateway (tens of milliseconds) sits around the middle of the frame and
 *   the 2 s timeouts near the top: neither flattens the other, and since
 *   the range never changes the picture never rescales.
 * - TIME is the round clock, zero at the left edge, over a horizon that
 *   grows in steps (2, 5, 10, 15… minutes). The line extends to the right
 *   in a frame that stands still, and is redrawn tighter only when it
 *   reaches the edge: a few times per round.
 */
import { locale } from "../../../i18n/index.ts";

export const WIDTH = 640;
export const HEIGHT = 170;

/** Bounds of the latency axis, in milliseconds. */
export const MIN_LATENCY_MS = 1;
export const MAX_LATENCY_MS = 10_000;

const DECADES = Math.log10(MAX_LATENCY_MS / MIN_LATENCY_MS);

/** The y coordinate of a latency. Values outside the axis sit on its edge. */
export function latencyY(latencyMs: number): number {
  const clamped = Math.min(MAX_LATENCY_MS, Math.max(MIN_LATENCY_MS, latencyMs));
  return HEIGHT * (1 - Math.log10(clamped / MIN_LATENCY_MS) / DECADES);
}

/** The grid lines: one per decade inside the axis, top first. */
export const GRID_MS = [1000, 100, 10] as const;

const MINUTE_MS = 60_000;

/** The horizons the time axis steps through, then every 30 minutes. */
export const HORIZONS_MS: readonly number[] = [
  2, 5, 10, 15, 20, 30, 45, 60,
].map((minutes) => minutes * MINUTE_MS);

const LONG_STEP_MS = 30 * MINUTE_MS;

/**
 * Width of the time axis for a round whose latest point is `elapsedMs` on
 * the round clock: the first horizon that holds it.
 */
export function horizonFor(elapsedMs: number): number {
  const horizon = HORIZONS_MS.find((step) => elapsedMs <= step);
  return horizon ?? Math.ceil(elapsedMs / LONG_STEP_MS) * LONG_STEP_MS;
}

/** The x coordinate of a time on the round clock, kept inside the frame. */
export function timeX(elapsedMs: number, horizonMs: number): number {
  const share = Math.min(1, Math.max(0, elapsedMs / horizonMs));
  return WIDTH * share;
}

const WHOLE = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 });
const ONE_DECIMAL = new Intl.NumberFormat(locale, {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

/**
 * A latency in milliseconds as a number to read: whole milliseconds, one
 * decimal below 10 ms. The unit is added by the caller.
 */
export function formatLatency(latencyMs: number): string {
  return latencyMs < 9.95
    ? ONE_DECIMAL.format(latencyMs)
    : WHOLE.format(latencyMs);
}
