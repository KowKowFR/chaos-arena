/**
 * What the latency chart says in words: the latest value, where it is
 * heading, and when the attack and the diagnoses happened. This is the text
 * alternative of the chart, and the trend shown next to the latest value.
 */
import { messages } from "../../../i18n/index.ts";
import type { DiagnosisLive, SloPoint } from "../../../live/index.ts";
import type { DiagnosisOutcome } from "../../../types/index.ts";
import { formatClock, parseTime } from "../clock/roundClock.ts";
import { formatLatency } from "./scale.ts";

const t = messages.live.latency;

export type TrendDirection = "rising" | "falling" | "steady";

export type Trend = {
  direction: TrendDirection;
  /** The value the latest one is compared with, in milliseconds. */
  fromMs: number;
  /** How much older that value is, in milliseconds. */
  overMs: number;
};

/** The latest value is compared with the one read this long before it. */
export const TREND_WINDOW_MS = 30_000;

/** A change by less than this factor, up or down, is "steady". */
export const TREND_FACTOR = 1.2;

/**
 * Where the p95 is heading: the latest value against the value read
 * {@link TREND_WINDOW_MS} earlier, or against the oldest one while the
 * series is shorter than that. `null` when the latest sample has no value
 * or there is nothing to compare it with.
 */
export function trendOf(points: readonly SloPoint[]): Trend | null {
  const latest = points.at(-1);
  const latestMs = latest?.sample.gateway_latency_p95_ms ?? null;
  if (latest === undefined || latestMs === null) {
    return null;
  }
  let reference: { latencyMs: number; t: number } | null = null;
  for (let index = points.length - 2; index >= 0; index -= 1) {
    const latencyMs = points[index].sample.gateway_latency_p95_ms;
    if (latencyMs === null) {
      continue;
    }
    reference = { latencyMs, t: points[index].t };
    if (latest.t - reference.t >= TREND_WINDOW_MS) {
      break;
    }
  }
  if (reference === null) {
    return null;
  }
  let direction: TrendDirection = "steady";
  if (latestMs >= reference.latencyMs * TREND_FACTOR) {
    direction = "rising";
  } else if (latestMs * TREND_FACTOR <= reference.latencyMs) {
    direction = "falling";
  }
  return {
    direction,
    fromMs: reference.latencyMs,
    overMs: latest.t - reference.t,
  };
}

/** A vertical marker of the chart: something that happened in the round. */
export type Marker = {
  /** Stable key: `attack`, or the `seq` of the diagnosis. */
  key: string;
  /** Time on the round clock, in milliseconds. */
  elapsedMs: number;
} & (
  | { kind: "attack" }
  | { kind: "diagnosis"; outcome: DiagnosisOutcome; attempt: number }
);

/**
 * The markers of a round, oldest first: when Red's attack was applied (its
 * time is public, what it is stays hidden) and each diagnosis Blue declared
 * with the grade the referee gave it.
 */
export function roundMarkers(
  originMs: number,
  attackedAt: string | null,
  diagnoses: readonly DiagnosisLive[],
): Marker[] {
  const markers: Marker[] = [];
  const attackMs = parseTime(attackedAt);
  if (attackMs !== null) {
    markers.push({
      key: "attack",
      kind: "attack",
      elapsedMs: Math.max(0, attackMs - originMs),
    });
  }
  for (const diagnosis of diagnoses) {
    const at = parseTime(diagnosis.at);
    if (at !== null) {
      markers.push({
        key: String(diagnosis.seq),
        kind: "diagnosis",
        elapsedMs: Math.max(0, at - originMs),
        outcome: diagnosis.graded.outcome,
        attempt: diagnosis.graded.attempt,
      });
    }
  }
  return markers.sort((a, b) => a.elapsedMs - b.elapsedMs);
}

/** `mm:ss` on the round clock. */
export function clockTime(elapsedMs: number): string {
  return formatClock(Math.floor(Math.max(0, elapsedMs) / 1000));
}

/** "660 ms". */
export function latencyText(latencyMs: number): string {
  return t.value(formatLatency(latencyMs));
}

function durationText(ms: number): string {
  const seconds = Math.round(ms / 1000);
  return seconds < 90
    ? t.summary.seconds(seconds)
    : t.summary.minutes(Math.round(seconds / 60));
}

/** One marker as a sentence. */
export function markerSentence(marker: Marker): string {
  const time = clockTime(marker.elapsedMs);
  return marker.kind === "attack"
    ? t.summary.attack(time)
    : t.summary.diagnosis(marker.attempt, time, t.outcomes[marker.outcome]);
}

export type ChartFacts = {
  hasRound: boolean;
  /** Zero of the time axis; `null` when nothing places the round in time. */
  originMs: number | null;
  /** The samples of the round, up to its end. */
  points: readonly SloPoint[];
  markers: readonly Marker[];
  /** Whether the round is finished. */
  over: boolean;
  /** Whether the connection to the referee is down. */
  stale: boolean;
  /** The SLO threshold, when the screen was given one. */
  thresholdMs?: number;
};

/** The text alternative of the chart. */
export function describeChart({
  hasRound,
  originMs,
  points,
  markers,
  over,
  stale,
  thresholdMs,
}: ChartFacts): string {
  if (!hasRound) {
    return t.summary.noRound;
  }
  const sentences: string[] = [];
  const latestMs = points.at(-1)?.sample.gateway_latency_p95_ms ?? null;

  if (points.length === 0) {
    sentences.push(t.summary.noSample);
  } else if (latestMs === null) {
    sentences.push(t.summary.noValue);
    const last = points.findLast(
      (point) => point.sample.gateway_latency_p95_ms !== null,
    );
    const lastMs = last?.sample.gateway_latency_p95_ms ?? null;
    if (last !== undefined && lastMs !== null && originMs !== null) {
      sentences.push(
        t.summary.lastValue(latencyText(lastMs), clockTime(last.t - originMs)),
      );
    }
  } else {
    const trend = trendOf(points);
    const value = latencyText(latestMs);
    if (trend === null) {
      sentences.push(t.summary.latest(value));
    } else if (trend.direction === "steady") {
      sentences.push(t.summary.latestSteady(value, durationText(trend.overMs)));
    } else {
      sentences.push(
        t.summary.latestMoving(
          value,
          t.trends[trend.direction],
          latencyText(trend.fromMs),
          durationText(trend.overMs),
        ),
      );
    }
    if (thresholdMs !== undefined) {
      const threshold = latencyText(thresholdMs);
      sentences.push(
        latestMs > thresholdMs
          ? t.summary.above(threshold)
          : t.summary.within(threshold),
      );
    }
  }

  const attack = markers.filter((marker) => marker.kind === "attack");
  const diagnoses = markers.filter((marker) => marker.kind === "diagnosis");
  sentences.push(
    ...(attack.length > 0 ? attack.map(markerSentence) : [t.summary.noAttack]),
    ...(diagnoses.length > 0
      ? diagnoses.map(markerSentence)
      : [t.summary.noDiagnosis]),
  );
  if (over) {
    sentences.push(t.summary.over);
  }
  if (stale) {
    sentences.push(t.summary.stale);
  }
  if (points.length > 0) {
    sentences.push(t.summary.scale);
  }
  return sentences.join(" ");
}
