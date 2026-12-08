/**
 * The line of the latency chart, built as the samples arrive.
 *
 * A sample is placed once: both scales stand still between two changes of
 * horizon (`scale.ts`), so a new sample only appends one segment to the
 * paths already built. {@link extendTrace} does that in constant time and
 * starts over only when what is already drawn is no longer valid: another
 * round, another horizon, or a series that lost its oldest points (the
 * store keeps the last 900).
 *
 * A sample without a value (the gateway served nothing) is a hole: the line
 * stops before it and starts again after it, it is never drawn as zero.
 */
import type { SloPoint } from "../../../live/index.ts";
import { HEIGHT, latencyY, timeX } from "./scale.ts";

/** What places a sample: a trace is only ever extended under one frame. */
export type Frame = {
  /** Zero of the time axis, in milliseconds since the epoch. */
  originMs: number;
  /** Width of the time axis, in milliseconds. */
  horizonMs: number;
};

/** A sample that has a value, placed in the viewBox. */
export type TracePoint = {
  seq: number;
  /** Time of the sample, in milliseconds since the epoch. */
  t: number;
  x: number;
  y: number;
  latencyMs: number;
};

export type Trace = {
  frame: Frame;
  /** Samples folded in so far, with or without a value. */
  count: number;
  firstSeq: number | null;
  lastSeq: number | null;
  /** Path of the line: one sub-path per run of samples that have a value. */
  line: string;
  /** Area under the runs that ended, each closed on the baseline. */
  areaClosed: string;
  /** Area under the run still growing, not closed yet. Empty between runs. */
  areaOpen: string;
  /** The last sample drawn: where the line ends. */
  tip: TracePoint | null;
  /** The latest sample when it has a value: where the head dot sits. */
  head: TracePoint | null;
  /**
   * How long the head takes to reach its place, in milliseconds: the time
   * between the last two samples when exactly one sample came after the
   * head of the previous trace, `0` when the picture has to be shown at once
   * (first drawing, several samples in one batch, the end of a hole, a new
   * frame).
   */
  glideMs: number;
};

/** A glide never lasts longer than two nominal ticks of the series. */
export const MAX_GLIDE_MS = 4000;

const coordinate = (value: number) => String(Number(value.toFixed(1)));

const join = (path: string, more: string) =>
  path === "" ? more : `${path} ${more}`;

function closed(areaOpen: string, tip: TracePoint): string {
  return `${areaOpen} L${coordinate(tip.x)} ${HEIGHT} Z`;
}

function sameFrame(a: Frame, b: Frame): boolean {
  return a.originMs === b.originMs && a.horizonMs === b.horizonMs;
}

/** Whether `points` is what `trace` was built from, plus newer samples. */
function continues(trace: Trace, points: readonly SloPoint[]): boolean {
  // An empty trace is the start of any series.
  if (trace.count === 0) {
    return true;
  }
  return (
    trace.count <= points.length &&
    points[0].seq === trace.firstSeq &&
    points[trace.count - 1].seq === trace.lastSeq
  );
}

/**
 * The trace of `points` under `frame`. Given the trace of an earlier, shorter
 * version of the same series under the same frame, only the new samples are
 * visited; when there is none, `previous` itself is returned.
 */
export function extendTrace(
  previous: Trace | null,
  points: readonly SloPoint[],
  frame: Frame,
): Trace {
  const base =
    previous !== null &&
    sameFrame(previous.frame, frame) &&
    continues(previous, points)
      ? previous
      : null;
  if (base !== null && base.count === points.length) {
    return base;
  }

  let line = base?.line ?? "";
  let areaClosed = base?.areaClosed ?? "";
  let areaOpen = base?.areaOpen ?? "";
  let tip = base?.tip ?? null;
  let head = base?.head ?? null;

  for (let index = base?.count ?? 0; index < points.length; index += 1) {
    const { seq, t, sample } = points[index];
    const latencyMs = sample.gateway_latency_p95_ms;
    if (
      latencyMs === null ||
      !Number.isFinite(latencyMs) ||
      !Number.isFinite(t)
    ) {
      if (areaOpen !== "" && tip !== null) {
        areaClosed = join(areaClosed, closed(areaOpen, tip));
        areaOpen = "";
      }
      head = null;
      continue;
    }
    const x = timeX(t - frame.originMs, frame.horizonMs);
    const y = latencyY(latencyMs);
    const at = `${coordinate(x)} ${coordinate(y)}`;
    if (areaOpen === "") {
      // `h0` gives a run of a single sample something to paint: a dot.
      line = join(line, `M${at}h0`);
      areaOpen = `M${coordinate(x)} ${HEIGHT} L${at}`;
    } else {
      line = `${line} L${at}`;
      areaOpen = `${areaOpen} L${at}`;
    }
    tip = { seq, t, x, y, latencyMs };
    head = tip;
  }

  // One sample came after the head of the previous trace, under the same
  // frame: the head glides to it. The series may have lost its oldest
  // sample at the same time (it is capped), which does not move the head.
  let glideMs = 0;
  if (
    previous !== null &&
    previous.head !== null &&
    head !== null &&
    sameFrame(previous.frame, frame) &&
    points.at(-2)?.seq === previous.lastSeq
  ) {
    glideMs = Math.min(MAX_GLIDE_MS, Math.max(0, head.t - previous.head.t));
  }

  return {
    frame,
    count: points.length,
    firstSeq: points[0]?.seq ?? null,
    lastSeq: points.at(-1)?.seq ?? null,
    line,
    areaClosed,
    areaOpen,
    tip,
    head,
    glideMs,
  };
}

/** Path of the tinted area under the whole line. Empty without a sample. */
export function traceArea(trace: Trace): string {
  if (trace.areaOpen === "" || trace.tip === null) {
    return trace.areaClosed;
  }
  return join(trace.areaClosed, closed(trace.areaOpen, trace.tip));
}

/**
 * The samples taken up to `untilMs`: the chart of a round stops with the
 * round. Returns `points` itself when nothing is cut.
 */
export function samplesUntil(
  points: readonly SloPoint[],
  untilMs: number | null,
): readonly SloPoint[] {
  if (untilMs === null) {
    return points;
  }
  let end = points.length;
  while (end > 0 && points[end - 1].t > untilMs) {
    end -= 1;
  }
  return end === points.length ? points : points.slice(0, end);
}
