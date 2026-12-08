import { describe, expect, it } from "vitest";
import type { SloPoint } from "../../../live/index.ts";
import {
  MAX_GLIDE_MS,
  extendTrace,
  samplesUntil,
  traceArea,
  type Frame,
} from "./trace.ts";

const ORIGIN = Date.UTC(2026, 11, 7, 14, 45, 0);

/** Two minutes: 640 units for 120 s, so one second is 5.33 units. */
const FRAME: Frame = { originMs: ORIGIN, horizonMs: 120_000 };

/** A sample `second` seconds into the round; `null` for no value. */
function sample(second: number, p95: number | null): SloPoint {
  const t = ORIGIN + second * 1000;
  return {
    seq: second + 1,
    at: new Date(t).toISOString(),
    t,
    sample: {
      gateway_error_rate: null,
      gateway_latency_p95_ms: p95,
      service_latency_p95_ms: {},
    },
  };
}

/** One sample every 2 s from the start of the round. */
const series = (...values: (number | null)[]) =>
  values.map((value, index) => sample(index * 2, value));

describe("extendTrace", () => {
  it("draws nothing without a sample", () => {
    const trace = extendTrace(null, [], FRAME);

    expect(trace.line).toBe("");
    expect(traceArea(trace)).toBe("");
    expect(trace.head).toBeNull();
    expect(trace.tip).toBeNull();
  });

  it("draws a line through the samples and closes the area on the baseline", () => {
    // 100 ms is the middle grid line (y 85), 1 s the upper one (y 42.5).
    const trace = extendTrace(null, series(100, 1000, 100), FRAME);

    expect(trace.line).toBe("M0 85h0 L10.7 42.5 L21.3 85");
    expect(traceArea(trace)).toBe(
      "M0 170 L0 85 L10.7 42.5 L21.3 85 L21.3 170 Z",
    );
    expect(trace.head).toMatchObject({ seq: 5, latencyMs: 100, y: 85 });
    expect(trace.head?.x).toBeCloseTo(21.33);
  });

  it("leaves a hole where a sample has no value, instead of going to zero", () => {
    const trace = extendTrace(
      null,
      series(100, 100, null, null, 1000, 1000),
      FRAME,
    );

    // Two sub-paths, nothing between 2 s and 8 s.
    expect(trace.line).toBe("M0 85h0 L10.7 85 M42.7 42.5h0 L53.3 42.5");
    expect(traceArea(trace)).toBe(
      "M0 170 L0 85 L10.7 85 L10.7 170 Z M42.7 170 L42.7 42.5 L53.3 42.5 L53.3 170 Z",
    );
  });

  it("paints a sample alone between two holes as a dot", () => {
    const trace = extendTrace(null, series(null, 100, null), FRAME);

    expect(trace.line).toBe("M10.7 85h0");
    expect(traceArea(trace)).toBe("M10.7 170 L10.7 85 L10.7 170 Z");
  });

  it("has no head while the latest sample has no value, and keeps its tip", () => {
    const trace = extendTrace(null, series(100, 1000, null), FRAME);

    expect(trace.head).toBeNull();
    expect(trace.tip).toMatchObject({ seq: 3, latencyMs: 1000 });
  });

  it("treats a value that is not a number as a hole", () => {
    const trace = extendTrace(null, series(100, Number.NaN, 100), FRAME);

    expect(trace.line).toBe("M0 85h0 M21.3 85h0");
  });

  it("gives the same picture extended sample by sample as built at once", () => {
    const values = [100, 120, null, 640, 660, null, null, 30, 2000, 118];
    const whole = extendTrace(null, series(...values), FRAME);

    let grown = extendTrace(null, [], FRAME);
    for (let count = 1; count <= values.length; count += 1) {
      grown = extendTrace(grown, series(...values.slice(0, count)), FRAME);
    }

    expect(grown.line).toBe(whole.line);
    expect(traceArea(grown)).toBe(traceArea(whole));
    expect(grown.head).toEqual(whole.head);
    expect(grown.count).toBe(values.length);
  });

  it("visits only the new samples when it extends a trace", () => {
    const points = series(...Array.from({ length: 900 }, () => 100));
    const before = extendTrace(null, points.slice(0, 899), {
      originMs: ORIGIN,
      horizonMs: 30 * 60_000,
    });
    // The samples already drawn can no longer be read: only their place in
    // the series is checked.
    let reads = 0;
    const guarded = points.map((point, index) =>
      index < 898
        ? {
            ...point,
            get sample(): SloPoint["sample"] {
              reads += 1;
              return point.sample;
            },
          }
        : point,
    );

    const after = extendTrace(before, guarded, before.frame);

    expect(reads).toBe(0);
    expect(after.count).toBe(900);
    expect(after.line.startsWith(before.line)).toBe(true);
    expect(after.line.slice(before.line.length)).toMatch(/^ L[\d.]+ 85$/);
  });

  it("answers with the same trace when there is nothing new", () => {
    const points = series(100, 120);
    const trace = extendTrace(null, points, FRAME);

    expect(extendTrace(trace, points, { ...FRAME })).toBe(trace);
    expect(extendTrace(trace, [...points], FRAME)).toBe(trace);

    const empty = extendTrace(null, [], FRAME);
    expect(extendTrace(empty, [], { ...FRAME })).toBe(empty);
  });

  it("places every sample again when the horizon changes", () => {
    const points = series(100, 1000);
    const narrow = extendTrace(null, points, FRAME);

    const wide = extendTrace(narrow, points, {
      originMs: ORIGIN,
      horizonMs: 300_000,
    });

    expect(narrow.line).toBe("M0 85h0 L10.7 42.5");
    expect(wide.line).toBe("M0 85h0 L4.3 42.5");
    expect(wide.glideMs).toBe(0);
  });

  it("starts over when the series lost its oldest sample, and still glides to the new one", () => {
    const first = extendTrace(null, series(100, 1000), FRAME);
    // The store is capped: it dropped the oldest sample to keep the new one.
    const trimmed = [sample(2, 1000), sample(4, 10)];

    const next = extendTrace(first, trimmed, FRAME);

    expect(next.line).toBe("M10.7 42.5h0 L21.3 127.5");
    expect(next.firstSeq).toBe(3);
    expect(next.glideMs).toBe(2000);
  });

  it("starts over, at once, when the series is another one", () => {
    const first = extendTrace(null, series(100, 1000), FRAME);
    const other = [sample(10, 30), sample(12, 30)];

    const next = extendTrace(first, other, FRAME);

    expect(next.line).toBe("M53.3 107.2h0 L64 107.2");
    expect(next.glideMs).toBe(0);
  });
});

describe("extendTrace, the glide of the head", () => {
  it("shows the first drawing at once", () => {
    expect(extendTrace(null, series(100, 120, 130), FRAME).glideMs).toBe(0);
    expect(extendTrace(null, series(100), FRAME).glideMs).toBe(0);
  });

  it("glides to one new sample over the time since the previous one", () => {
    const before = extendTrace(null, series(100, 120), FRAME);

    const after = extendTrace(before, series(100, 120, 130), FRAME);

    expect(after.glideMs).toBe(2000);

    // The series does not tick exactly every 2 s.
    const late = [...series(100, 120, 130), sample(6.5, 140)];
    expect(extendTrace(after, late, FRAME).glideMs).toBe(2500);
  });

  it("shows several new samples at once: a straight glide would leave the line", () => {
    const before = extendTrace(null, series(100, 120), FRAME);

    const after = extendTrace(before, series(100, 120, 640, 660), FRAME);

    expect(after.glideMs).toBe(0);
  });

  it("does not glide out of a hole, nor into one", () => {
    const before = extendTrace(null, series(100, 120), FRAME);

    const hole = extendTrace(before, series(100, 120, null), FRAME);
    expect(hole.glideMs).toBe(0);

    const back = extendTrace(hole, series(100, 120, null, 640), FRAME);
    expect(back.glideMs).toBe(0);
    expect(back.head).toMatchObject({ latencyMs: 640 });
  });

  it("never glides for longer than two ticks", () => {
    const before = extendTrace(null, series(100), FRAME);

    const after = extendTrace(before, [sample(0, 100), sample(30, 120)], FRAME);

    expect(after.glideMs).toBe(MAX_GLIDE_MS);
  });
});

describe("samplesUntil", () => {
  const points = series(100, 120, 130, 140);

  it("keeps the series as it is while the round is played", () => {
    expect(samplesUntil(points, null)).toBe(points);
  });

  it("keeps the series as it is when the round ended after its last sample", () => {
    expect(samplesUntil(points, ORIGIN + 6000)).toBe(points);
  });

  it("cuts the samples taken after the end of the round", () => {
    expect(samplesUntil(points, ORIGIN + 3000)).toEqual(points.slice(0, 2));
    expect(samplesUntil(points, ORIGIN - 1)).toEqual([]);
  });
});
