/**
 * What the SLO samples of a round say about each service and each call of
 * the traffic map. One pure function, from the series to the state drawn.
 *
 * WHAT THE STREAM GIVES. A `slo.sample` carries the p95 latency each service
 * measured on its own requests, and the error rate of the gateway. It gives
 * no measurement per call, no health flag, no SLO threshold, nothing about
 * PostgreSQL, and Red's attack only once the round is over.
 *
 * REFERENCE. With no threshold to compare with, a value is rated against the
 * round itself: the median of the samples taken while the round was calm,
 * that is before Red's attack was applied (`calmEnd`). When the attack was
 * applied is public; what it is plays no part here. Below
 * `MIN_CALM_SAMPLES` calm values there is no baseline and nothing is rated.
 *
 * RULE, per service, on its own p95:
 * - `unknown`: the round has no sample;
 * - `silent`: the latest sample has no value for it (a service without a
 *   pod, or without a request, reports nothing; that is not zero);
 * - `unrated`: a value, but no calm baseline to rate it against;
 * - `slow`: the p95 rose to `baseline + max(50 % of it, 100 ms)` or more,
 *   and has not come back under `baseline + max(25 % of it, 50 ms)` since;
 * - `ok`: otherwise.
 * The gateway error rate follows the same rule with `high` in place of
 * `slow`: it enters 2 points above its calm median and leaves under 1 point.
 *
 * The two limits are the hysteresis: a value that hovers between them keeps
 * the state it had, so the map does not blink. The p95 is already smoothed
 * over 30 s by its recording rule, so no further delay is added.
 *
 * CALLS. The duration a service measures runs from the arrival of a request
 * to its response (docs/observability.md), so it is a lower bound of what
 * its caller waits. A call therefore takes the reading of the service it
 * leads to: `gateway → tasks` is slow when `tasks` is, by the rise of the
 * p95 of `tasks`. Nothing says where the time is lost beyond that service:
 * the map never blames a call for the slowness of its caller.
 */
import type { PhaseEntry, SloPoint } from "../../../live/index.ts";
import type { Phase, Service, SloSample } from "../../../types/index.ts";

/** The services of the map, in the order requests cross them. */
export const SERVICES = [
  "gateway",
  "tasks",
  "notifier",
] as const satisfies readonly Service[];

/** The calls of the map: `from` calls `to`. */
export const EDGES = [
  { id: "gateway-tasks", from: "gateway", to: "tasks" },
  { id: "tasks-notifier", from: "tasks", to: "notifier" },
] as const satisfies readonly { id: string; from: Service; to: Service }[];

export type EdgeId = (typeof EDGES)[number]["id"];

/** Calm values needed for a baseline: 6 s of calm at one sample per 2 s. */
export const MIN_CALM_SAMPLES = 3;

/** A p95 is slow from `baseline + max(ratio × baseline, floorMs)`. */
export const SLOW_ENTER = { ratio: 0.5, floorMs: 100 };
/** A slow p95 is back to normal under this limit. */
export const SLOW_EXIT = { ratio: 0.25, floorMs: 50 };

/** The error rate is high from this many points of ratio above its baseline. */
export const ERRORS_ENTER = 0.02;
/** A high error rate is back to normal under this limit. */
export const ERRORS_EXIT = 0.01;

/**
 * One series of the stream, rated. `Raised` names the state above the
 * baseline: `slow` for a latency, `high` for the error rate.
 */
export type Reading<Raised extends string> = {
  status: "unknown" | "silent" | "unrated" | "ok" | Raised;
  /** Latest value. `null` when unknown or silent. */
  value: number | null;
  /** Median of the calm values. `null` without enough of them. */
  baseline: number | null;
  /** `value - baseline`, when both exist. */
  delta: number | null;
};

/** The p95 latency of a service, in milliseconds. */
export type ServiceReading = Reading<"slow">;

/** The error rate of the gateway, as a ratio between 0 and 1. */
export type ErrorReading = Reading<"high">;

export type ServiceStatus = ServiceReading["status"];
export type ErrorStatus = ErrorReading["status"];

export type TrafficState = {
  /** Whether the round has at least one sample. */
  sampled: boolean;
  services: Record<Service, ServiceReading>;
  /** Each call, with the reading of the service it leads to. */
  edges: Record<EdgeId, ServiceReading>;
  /** Share of the gateway's answers that are errors. */
  errors: ErrorReading;
};

type Limits = { enter: number; exit: number };

const AFTER_ATTACK: readonly Phase[] = [
  "in_progress",
  "recovering",
  "finished",
];

/**
 * The instant the calm of a round ends, in milliseconds since the epoch:
 * samples taken before it make the baseline.
 *
 * It is when Red's attack was applied. Should that event be missing, it is
 * the entry into the first phase that follows the attack, provided the
 * phases before it were received. `Infinity` while the round is still calm,
 * `0` when its start was missed: nothing is then known to be calm.
 */
export function calmEnd(
  attackedAt: string | null,
  phases: readonly PhaseEntry[],
): number {
  if (attackedAt !== null) {
    return Date.parse(attackedAt);
  }
  const index = phases.findIndex((entry) => AFTER_ATTACK.includes(entry.phase));
  if (index > 0) {
    return Date.parse(phases[index].at);
  }
  return index === -1 && phases.length > 0 ? Infinity : 0;
}

/** A value of the stream, or `null` for a missing or unusable one. */
function finite(value: number | null | undefined): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** The p95 a sample has for `service`. The gateway has it in two fields. */
function latencyOf(sample: SloSample, service: Service): number | null {
  const value = finite(sample.service_latency_p95_ms[service]);
  return value === null && service === "gateway"
    ? finite(sample.gateway_latency_p95_ms)
    : value;
}

function median(values: readonly number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
}

function slowLimits(baseline: number): Limits {
  return {
    enter: baseline + Math.max(baseline * SLOW_ENTER.ratio, SLOW_ENTER.floorMs),
    exit: baseline + Math.max(baseline * SLOW_EXIT.ratio, SLOW_EXIT.floorMs),
  };
}

function errorLimits(baseline: number): Limits {
  return { enter: baseline + ERRORS_ENTER, exit: baseline + ERRORS_EXIT };
}

/** Rates the series `valueOf` reads from the samples, oldest first. */
function rate<Raised extends string>(
  points: readonly SloPoint[],
  calmUntil: number,
  valueOf: (sample: SloSample) => number | null,
  limitsOf: (baseline: number) => Limits,
  raised: Raised,
): Reading<Raised> {
  const latest = points.at(-1);
  if (latest === undefined) {
    return { status: "unknown", value: null, baseline: null, delta: null };
  }

  const calm = points
    .filter((point) => point.t < calmUntil)
    .map((point) => valueOf(point.sample))
    .filter((value) => value !== null);
  const baseline = calm.length >= MIN_CALM_SAMPLES ? median(calm) : null;

  const value = valueOf(latest.sample);
  if (value === null) {
    return { status: "silent", value: null, baseline, delta: null };
  }
  if (baseline === null) {
    return { status: "unrated", value, baseline: null, delta: null };
  }

  // The whole series is replayed so that the state depends on the samples
  // alone, whenever they are read. A sample without a value changes nothing.
  const { enter, exit } = limitsOf(baseline);
  let isRaised = false;
  for (const point of points) {
    const past = valueOf(point.sample);
    if (past !== null) {
      isRaised = isRaised ? past >= exit : past >= enter;
    }
  }

  return {
    status: isRaised ? raised : "ok",
    value,
    baseline,
    delta: value - baseline,
  };
}

/**
 * The state of the map after `points`, the SLO series of a round, oldest
 * first. `calmUntil` comes from {@link calmEnd}.
 */
export function trafficState(
  points: readonly SloPoint[],
  calmUntil: number,
): TrafficState {
  const service = (name: Service) =>
    rate(
      points,
      calmUntil,
      (sample) => latencyOf(sample, name),
      slowLimits,
      "slow",
    );
  const services: Record<Service, ServiceReading> = {
    gateway: service("gateway"),
    tasks: service("tasks"),
    notifier: service("notifier"),
  };

  return {
    sampled: points.length > 0,
    services,
    edges: {
      "gateway-tasks": services.tasks,
      "tasks-notifier": services.notifier,
    },
    errors: rate(
      points,
      calmUntil,
      (sample) => finite(sample.gateway_error_rate),
      errorLimits,
      "high",
    ),
  };
}
