/**
 * The bars of "Points at this step" (design/reference/05-replay.dc.html).
 *
 * The scoring table is the referee's and has no maximum the screen could
 * use (docs/read-api.md, open point 1), so the bars share the scale of the
 * round: the highest score either side reached at any step fills a bar.
 * The scale is the same for every step, so a bar that grows is a score that
 * grew.
 */
import { locale } from "../../i18n/index.ts";
import type { RoundStep } from "../../types/index.ts";

/** The highest score of either side over `steps`; 0 when none is positive. */
export function scoreScale(steps: readonly RoundStep[]): number {
  let highest = 0;
  for (const { score } of steps) {
    highest = Math.max(highest, score.red, score.blue);
  }
  return highest;
}

/** `share` (0 to 1) as a CSS percentage, to a tenth: `29.6%`, `100%`. */
export function percent(share: number): string {
  const clamped = Number.isFinite(share) ? Math.min(1, Math.max(0, share)) : 0;
  return `${Number((clamped * 100).toFixed(1))}%`;
}

/**
 * The width of the bar of `points` on a scale of `scale`. Points can be
 * negative (penalties): such a bar is empty, and the number next to it says
 * how far below zero the side is.
 */
export function barWidth(points: number, scale: number): string {
  return scale > 0 ? percent(points / scale) : "0%";
}

const format = new Intl.NumberFormat(locale);

/** Points as the card prints them: `135`, `1,250`, `-10`. */
export function formatPoints(points: number): string {
  return format.format(points);
}
