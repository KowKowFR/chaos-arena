import { describe, expect, it } from "vitest";
import {
  GRID_MS,
  HEIGHT,
  HORIZONS_MS,
  WIDTH,
  formatLatency,
  horizonFor,
  latencyY,
  timeX,
} from "./scale.ts";

const MINUTE = 60_000;

describe("latencyY", () => {
  it("spreads 1 ms to 10 s over the frame, one quarter per decade", () => {
    expect(latencyY(1)).toBeCloseTo(HEIGHT);
    expect(latencyY(10)).toBeCloseTo(127.5);
    expect(latencyY(100)).toBeCloseTo(85);
    expect(latencyY(1000)).toBeCloseTo(42.5);
    expect(latencyY(10_000)).toBeCloseTo(0);
  });

  it("puts its grid lines where the mockup has them: 42, 85 and 128", () => {
    const mockup = [42, 85, 128];

    GRID_MS.forEach((latencyMs, index) => {
      expect(Math.abs(latencyY(latencyMs) - mockup[index])).toBeLessThanOrEqual(
        0.5,
      );
    });
    expect(HEIGHT).toBe(170);
    expect(WIDTH).toBe(640);
  });

  it("keeps a calm gateway off the baseline when timeouts are on screen", () => {
    const calm = latencyY(30);
    const timeout = latencyY(2000);

    // 30 ms sits a third of the way up; 2 s is not cut at the top.
    expect(HEIGHT - calm).toBeGreaterThan(HEIGHT / 3);
    expect(timeout).toBeGreaterThan(HEIGHT / 10);
    // A change by a tenth of a calm value is still a visible step.
    expect(latencyY(30) - latencyY(33)).toBeGreaterThan(1.5);
  });

  it("rises with the latency, by the same step for the same ratio", () => {
    expect(latencyY(60)).toBeLessThan(latencyY(30));
    expect(latencyY(30) - latencyY(60)).toBeCloseTo(
      latencyY(1000) - latencyY(2000),
    );
  });

  it("holds a value outside the axis on its edge", () => {
    expect(latencyY(0)).toBeCloseTo(HEIGHT);
    expect(latencyY(0.2)).toBeCloseTo(HEIGHT);
    expect(latencyY(60_000)).toBeCloseTo(0);
  });
});

describe("horizonFor", () => {
  it("starts at two minutes, the window of the mockup", () => {
    expect(horizonFor(0)).toBe(2 * MINUTE);
    expect(horizonFor(80_000)).toBe(2 * MINUTE);
  });

  it("steps to the next horizon only once the edge is passed", () => {
    expect(horizonFor(2 * MINUTE)).toBe(2 * MINUTE);
    expect(horizonFor(2 * MINUTE + 1)).toBe(5 * MINUTE);
    expect(horizonFor(5 * MINUTE + 1)).toBe(10 * MINUTE);
    expect(horizonFor(10 * MINUTE)).toBe(10 * MINUTE);
  });

  it("steps a handful of times over the thirty minutes the store keeps", () => {
    const horizons = new Set<number>();
    for (let elapsed = 0; elapsed <= 30 * MINUTE; elapsed += 2000) {
      horizons.add(horizonFor(elapsed));
    }

    expect([...horizons]).toEqual(HORIZONS_MS.slice(0, 6));
  });

  it("goes on by half hours past the last step", () => {
    expect(horizonFor(60 * MINUTE)).toBe(60 * MINUTE);
    expect(horizonFor(61 * MINUTE)).toBe(90 * MINUTE);
    expect(horizonFor(200 * MINUTE)).toBe(210 * MINUTE);
  });
});

describe("timeX", () => {
  it("puts the start of the round on the left edge and the horizon on the right", () => {
    expect(timeX(0, 2 * MINUTE)).toBe(0);
    expect(timeX(MINUTE, 2 * MINUTE)).toBe(WIDTH / 2);
    expect(timeX(2 * MINUTE, 2 * MINUTE)).toBe(WIDTH);
  });

  it("keeps a time outside the axis on its edge", () => {
    expect(timeX(-5000, 2 * MINUTE)).toBe(0);
    expect(timeX(3 * MINUTE, 2 * MINUTE)).toBe(WIDTH);
  });
});

describe("formatLatency", () => {
  it("reads whole milliseconds, with a decimal below 10 ms", () => {
    expect(formatLatency(660)).toBe("660");
    expect(formatLatency(119.6)).toBe("120");
    expect(formatLatency(4.84)).toBe("4,8");
    expect(formatLatency(9.96)).toBe("10");
    expect(formatLatency(2034.4)).toBe("2\u202f034");
  });
});
