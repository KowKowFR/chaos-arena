/**
 * The stacked token chart of the Usage screen: what it draws, from the
 * `series` of the report, and how it says it in words.
 *
 * Every point of the series holds the tokens of its own bucket
 * (docs/read-api.md, `UsageSeries`):
 *
 * | Bucket | Chart | Horizontal axis |
 * | --- | --- | --- |
 * | `time` (a round) | the running sum, which the UI adds up as the contract says | the round clock, from 00:00 to the longest the round may last |
 * | `round` (a tournament) | the tokens of each round | the rounds opened so far |
 * | `day` (a month) | the tokens of each UTC day | the days of the month so far |
 *
 * Blue is stacked on Red: the red line is Red's tokens, the blue line Red's
 * plus Blue's.
 *
 * The series is not brought up to date by the stream (its buckets are the
 * referee's): it moves with each report, every ten seconds while the
 * tournament in scope runs.
 */
import { messages } from "../../i18n/index.ts";
import { areaPath, linePath } from "../../motion/linePath.ts";
import type { UsageReport } from "../../types/index.ts";
import { formatCount } from "../../ui/format.ts";
import {
  formatDay,
  formatMonth,
  formatRoundClock,
  padNumber,
  tournamentName,
} from "./format.ts";

const t = messages.usage.chart;

// Geometry of the mockup (design/reference/06-usage.dc.html): a 640 x 220
// viewBox, the baseline on y = 219 and 205 units above it for the stack,
// whose tallest point reaches 1 / 1.15 of them.
export const CHART_WIDTH = 640;
export const CHART_HEIGHT = 220;
export const BASELINE_Y = 219;
export const PLOT_HEIGHT = 205;
export const HEADROOM = 1.15;
/** The horizontal grid lines. */
export const GRID_YS: readonly number[] = [55, 110, 165, 219];

/** One point of the chart: its position and the tokens of each side. */
export type ChartPoint = { x: number; red: number; blue: number };

export type ChartModel = {
  /** The card title. */
  title: string;
  /** Left to right, at least one when there is anything to draw. */
  points: ChartPoint[];
  /** Under the left edge, the middle and the right edge; "" for none. */
  axis: readonly [string, string, string];
  /** Tokens of each side over the series. */
  red: number;
  blue: number;
  /** Whether the series holds no token at all. */
  empty: boolean;
  /** What the chart shows, in words: its text alternative. */
  summary: string;
};

/** The labels of the first, middle and last bucket, without repeats. */
function edgeLabels(labels: readonly string[]): [string, string, string] {
  const last = labels.length - 1;
  if (last < 0) {
    return ["", "", ""];
  }
  const middle = Math.floor(last / 2);
  return [
    labels[0],
    middle > 0 && middle < last ? labels[middle] : "",
    last > 0 ? labels[last] : "",
  ];
}

type Tokens = { red: number; blue: number };

/**
 * Buckets spread evenly over the width, the first on the left edge and the
 * last on the right one. A single bucket is drawn across the whole width.
 */
function spread(values: readonly Tokens[]): ChartPoint[] {
  if (values.length === 1) {
    const [only] = values;
    return [
      { x: 0, ...only },
      { x: CHART_WIDTH, ...only },
    ];
  }
  return values.map((value, index) => ({
    x: (index / (values.length - 1)) * CHART_WIDTH,
    ...value,
  }));
}

/** The bucket with the most tokens, the first of equals; `null` for none. */
function peakIndex(values: readonly Tokens[]): number | null {
  let best: number | null = null;
  values.forEach((value, index) => {
    const most = best === null ? -1 : values[best].red + values[best].blue;
    if (value.red + value.blue > most) {
      best = index;
    }
  });
  return best;
}

function roundChart(report: UsageReport): ChartModel {
  const { series } = report;
  const bucketMs = series.bucket_ms ?? 0;
  const number = report.rounds[0]?.round.number ?? null;
  // The longest the round may last; without a tournament, what the series
  // covers.
  const durationMs = Math.max(
    report.tournament?.config.max_round_duration_ms ??
      series.points.length * bucketMs,
    1,
  );
  let red = 0;
  let blue = 0;
  const points: ChartPoint[] = [{ x: 0, red: 0, blue: 0 }];
  series.points.forEach((point, index) => {
    red += point.red_tokens;
    blue += point.blue_tokens;
    const endMs = (index + 1) * bucketMs;
    points.push({
      x: Math.min(CHART_WIDTH, (endMs / durationMs) * CHART_WIDTH),
      red,
      blue,
    });
  });
  const empty = red + blue === 0;
  return {
    title:
      number === null ? t.title.roundNone : t.title.round(padNumber(number)),
    points,
    axis: [
      formatRoundClock(0),
      formatRoundClock(durationMs / 2),
      formatRoundClock(durationMs),
    ],
    red,
    blue,
    empty,
    summary: empty
      ? t.summary.empty
      : t.summary.round(
          padNumber(number ?? 0),
          formatCount(red),
          formatCount(blue),
        ),
  };
}

/** How a chart of buckets names them. */
type BucketWords = {
  /** Under the axis, for each bucket. */
  labels: readonly string[];
  /** The first sentence of the text alternative. */
  summarize: (count: number, red: string, blue: string) => string;
  /** The second one: the bucket `index` used the most. */
  peak: (index: number, tokens: string) => string;
};

function bucketChart(
  report: UsageReport,
  title: string,
  { labels, summarize, peak }: BucketWords,
): ChartModel {
  const values: Tokens[] = report.series.points.map((point) => ({
    red: point.red_tokens,
    blue: point.blue_tokens,
  }));
  let red = 0;
  let blue = 0;
  for (const value of values) {
    red += value.red;
    blue += value.blue;
  }
  const empty = red + blue === 0;
  const top = peakIndex(values);
  const sentences = [
    summarize(values.length, formatCount(red), formatCount(blue)),
  ];
  if (top !== null) {
    sentences.push(peak(top, formatCount(values[top].red + values[top].blue)));
  }
  return {
    title,
    points: spread(values),
    axis: edgeLabels(labels),
    red,
    blue,
    empty,
    summary: empty ? t.summary.empty : sentences.join(" "),
  };
}

/** What the chart of `report` draws, and its words. */
export function chartModel(report: UsageReport): ChartModel {
  const { series } = report;
  switch (series.bucket) {
    case "time":
      return roundChart(report);
    case "round": {
      const numbers = series.points.map((point, index) =>
        padNumber(point.round_number ?? index + 1),
      );
      return bucketChart(
        report,
        report.tournament === null
          ? t.title.tournamentNone
          : t.title.tournament(
              tournamentName(report.tournament, t.title.unnamed),
            ),
        {
          labels: numbers.map((number) => t.roundAxis(number)),
          summarize: t.summary.rounds,
          peak: (index, tokens) => t.summary.peakRound(numbers[index], tokens),
        },
      );
    }
    case "day": {
      const days = series.points.map((point) => formatDay(point.start));
      return bucketChart(
        report,
        t.title.month(formatMonth(report.budget.period_start)),
        {
          labels: days,
          summarize: t.summary.days,
          peak: (index, tokens) => t.summary.peakDay(days[index], tokens),
        },
      );
    }
  }
}

export type ChartPaths = {
  redLine: string;
  blueLine: string;
  redArea: string;
  blueArea: string;
};

/**
 * The four paths of the chart, the stack grown to `progress` (0 to 1) of
 * its height: the count-up of the entrance.
 */
export function chartPaths(
  points: readonly ChartPoint[],
  progress: number,
): ChartPaths {
  const top = Math.max(0, ...points.map((point) => point.red + point.blue));
  const max = top > 0 ? top * HEADROOM : 1;
  const y = (tokens: number) =>
    BASELINE_Y - (tokens / max) * PLOT_HEIGHT * progress;
  const red = points.map((point) => ({ x: point.x, y: y(point.red) }));
  const blue = points.map((point) => ({
    x: point.x,
    y: y(point.red + point.blue),
  }));
  return {
    redLine: linePath(red),
    blueLine: linePath(blue),
    redArea: areaPath(red, BASELINE_Y),
    blueArea: areaPath(blue, BASELINE_Y),
  };
}
