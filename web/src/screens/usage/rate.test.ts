import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Side, UsageCall } from "../../types/index.ts";
import {
  RATE_TICK_MS,
  RATE_WINDOW_MS,
  SPARK_BARS,
  SPARK_EMPTY_PX,
  SPARK_MAX_PX,
  SPARK_MIN_PX,
  barHeights,
  currentRate,
  refereeNow,
  sparkline,
  useWallClock,
} from "./rate.ts";

const NOW = Date.parse("2026-12-07T15:07:00Z");

/** A call of `tokens` tokens received `secondsAgo` before {@link NOW}. */
function call(
  seq: number,
  secondsAgo: number,
  tokens: number,
  side: Side = "blue",
): UsageCall {
  return {
    seq,
    at: new Date(NOW - secondsAgo * 1000).toISOString(),
    usage: {
      round_id: "round",
      side,
      model: "claude-opus-5-5",
      input_tokens: tokens,
      output_tokens: 0,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: 0,
      duration_ms: 1000,
      cost_micro_usd: 1000,
    },
  };
}

describe("refereeNow", () => {
  it("adds the time elapsed here since the report to the report's own time", () => {
    const received = 1_000_000;

    expect(refereeNow("2026-12-07T15:07:00Z", received, received)).toBe(NOW);
    expect(
      refereeNow("2026-12-07T15:07:00Z", received, received + 25_000),
    ).toBe(NOW + 25_000);
  });

  it("never goes back before the report", () => {
    expect(refereeNow("2026-12-07T15:07:00Z", 5000, 4000)).toBe(NOW);
  });
});

describe("currentRate", () => {
  it("divides the tokens of the last minute by its 60 seconds", () => {
    const calls = [call(3, 25, 4570), call(2, 48, 4340), call(1, 98, 3310)];

    expect(RATE_WINDOW_MS).toBe(60_000);
    expect(currentRate(calls, NOW)).toBeCloseTo((4570 + 4340) / 60);
  });

  it("drops a call once it is a minute old, and is zero without calls", () => {
    const calls = [call(1, 60, 6000)];

    expect(currentRate(calls, NOW)).toBe(0);
    expect(currentRate(calls, NOW - 1)).toBe(100);
    expect(currentRate([], NOW)).toBe(0);
  });

  it("counts a call stamped after the estimate of now as just received", () => {
    expect(currentRate([call(1, -2, 600)], NOW)).toBe(10);
  });
});

describe("sparkline", () => {
  it("puts the calls of the last two minutes in 24 bars of 5 s, the newest on the right", () => {
    // NOW is on a 5 s boundary: the last bar starts at NOW.
    const bars = sparkline(
      [call(4, 0, 100), call(3, 3, 50), call(2, 12, 70), call(1, 200, 999)],
      NOW,
    );

    expect(bars).toHaveLength(SPARK_BARS);
    expect(bars[23]).toBe(100);
    expect(bars[22]).toBe(50);
    expect(bars[20]).toBe(70);
    expect(bars.reduce((sum, tokens) => sum + tokens, 0)).toBe(220);
  });

  it("moves one bar to the left every 5 s", () => {
    const calls = [call(1, 0, 100)];

    expect(sparkline(calls, NOW + 4999).indexOf(100)).toBe(23);
    expect(sparkline(calls, NOW + 5000).indexOf(100)).toBe(22);
  });

  it("scales the bars between 6 and 18 px, 2 px when empty", () => {
    expect([SPARK_MIN_PX, SPARK_MAX_PX, SPARK_EMPTY_PX]).toEqual([6, 18, 2]);
    expect(barHeights([0, 50, 100])).toEqual([2, 12, 18]);
    expect(barHeights([0, 0])).toEqual([2, 2]);
  });
});

describe("useWallClock", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("reads the clock once a second while it runs, with no timer otherwise", () => {
    const { result, rerender, unmount } = renderHook(
      ({ running }) => useWallClock(running),
      { initialProps: { running: true } },
    );
    expect(result.current).toBe(NOW);

    act(() => vi.advanceTimersByTime(RATE_TICK_MS));
    expect(result.current).toBe(NOW + 1000);

    rerender({ running: false });
    expect(vi.getTimerCount()).toBe(0);
    act(() => vi.advanceTimersByTime(5000));
    expect(result.current).toBe(NOW + 1000);

    rerender({ running: true });
    expect(result.current).toBe(NOW + 6000);
    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
