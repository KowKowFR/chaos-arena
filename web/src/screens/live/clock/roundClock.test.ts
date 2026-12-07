import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ROUND_7,
  ROUND_8,
  clock,
  event,
  finished,
  opened,
  round,
  slo,
  text,
} from "../../../live/fixtures.ts";
import { ingest, type LiveStore } from "../../../live/index.ts";
import { createLiveStore } from "../../../live/store.ts";
import {
  createRoundClock,
  formatClock,
  parseTime,
  roundElapsedMs,
  stoppedAt,
} from "./roundClock.ts";
import { createServerClock } from "./serverClock.ts";

describe("parseTime", () => {
  it("reads an ISO timestamp, and nothing from a missing or broken one", () => {
    expect(parseTime("2026-12-07T14:45:08Z")).toBe(
      Date.UTC(2026, 11, 7, 14, 45, 8),
    );
    expect(parseTime(null)).toBeNull();
    expect(parseTime("soon")).toBeNull();
  });
});

describe("roundElapsedMs", () => {
  it("has no time for a round that has no start", () => {
    expect(roundElapsedMs(null, null, 5000)).toBeNull();
  });

  it("runs from the opening to now while the round is played", () => {
    expect(roundElapsedMs(1000, null, 62_500)).toBe(61_500);
  });

  it("stops at the end of the round, whatever the time is now", () => {
    expect(roundElapsedMs(1000, 461_000, 9_999_999)).toBe(460_000);
  });

  it("never goes below zero when the estimate of now is behind", () => {
    expect(roundElapsedMs(1000, null, 400)).toBe(0);
  });
});

describe("formatClock", () => {
  it.each([
    [0, "00:00"],
    [59, "00:59"],
    [60, "01:00"],
    [461, "07:41"],
    [600, "10:00"],
    [6000, "100:00"],
  ])("writes %i s as %s", (seconds, expected) => {
    expect(formatClock(seconds)).toBe(expected);
  });
});

describe("createRoundClock", () => {
  let store: LiveStore;
  let seconds: (number | null)[];

  /** The clock of `roundId`, running, with every value it showed. */
  function run(roundId: string | null = ROUND_7) {
    const roundClock = createRoundClock(roundId, {
      store,
      clock: createServerClock(store),
    });
    seconds = [roundClock.getSeconds()];
    const leave = roundClock.subscribe(() => {
      seconds.push(roundClock.getSeconds());
    });
    return { roundClock, leave };
  }

  beforeEach(() => {
    vi.useFakeTimers();
    store = createLiveStore();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("shows nothing while there is no round", () => {
    const { roundClock } = run(null);

    vi.advanceTimersByTime(5000);

    expect(roundClock.getSeconds()).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("starts with the round and ticks once per second on its own", () => {
    const { roundClock } = run();
    // `opened(1)` is stamped one second after the round opened.
    ingest(store, [opened(1)]);
    expect(roundClock.getSeconds()).toBe(1);

    vi.advanceTimersByTime(4000);

    expect(seconds).toEqual([null, 1, 2, 3, 4, 5]);
  });

  it("changes on the second of the round, not of the moment it was mounted", () => {
    const { roundClock } = run();
    ingest(store, [
      opened(1),
      slo(2, 120, { at: new Date(Date.parse(clock(1)) + 700).toISOString() }),
    ]);
    expect(roundClock.getSeconds()).toBe(1);

    vi.advanceTimersByTime(299);
    expect(roundClock.getSeconds()).toBe(1);
    vi.advanceTimersByTime(1);
    expect(roundClock.getSeconds()).toBe(2);
    vi.advanceTimersByTime(1000);
    expect(roundClock.getSeconds()).toBe(3);
  });

  it("does not drift: it shows the time that passed, not the ticks it counted", () => {
    const { roundClock } = run();
    ingest(store, [opened(1)]);

    // An hour of time handed out in slices that never fall on a second.
    for (let slice = 0; slice < 3600; slice += 1) {
      vi.advanceTimersByTime(1001);
    }

    // 1 s + 3600 x 1.001 s = 3604.6 s.
    expect(roundClock.getSeconds()).toBe(3604);
  });

  it("is not moved by events that say nothing new about the time", () => {
    const { roundClock } = run();
    ingest(store, [opened(1)]);
    vi.advanceTimersByTime(2400);

    ingest(store, [text(2, "blue", "The p95 "), slo(3, 660)]);
    expect(roundClock.getSeconds()).toBe(3);

    vi.advanceTimersByTime(600);
    expect(roundClock.getSeconds()).toBe(4);
    expect(seconds).toEqual([null, 1, 2, 3, 4]);
  });

  it("catches up with the referee across a phase change", () => {
    const { roundClock } = run();
    ingest(store, [opened(1)]);
    vi.advanceTimersByTime(5000);
    expect(roundClock.getSeconds()).toBe(6);

    // The round entered `attack` 8 s after it opened: the local estimate
    // was 2 s behind.
    ingest(store, [
      event(
        2,
        { type: "round.phase", data: { phase: "attack" } },
        { at: clock(8) },
      ),
    ]);
    expect(roundClock.getSeconds()).toBe(8);

    vi.advanceTimersByTime(1000);
    expect(roundClock.getSeconds()).toBe(9);
  });

  it("does not go back when a phase change arrives late", () => {
    const { roundClock } = run();
    ingest(store, [opened(1)]);
    vi.advanceTimersByTime(9000);

    ingest(store, [
      event(
        2,
        { type: "round.phase", data: { phase: "attack" } },
        { at: clock(8) },
      ),
    ]);

    expect(roundClock.getSeconds()).toBe(10);
  });

  it("freezes at the end of the round and stops its timer", () => {
    const { roundClock } = run();
    ingest(store, [opened(1)]);
    vi.advanceTimersByTime(3000);

    // `finished(461)`: over 7 min 41 s after the opening.
    ingest(store, [finished(461)]);
    expect(roundClock.getSeconds()).toBe(461);
    expect(vi.getTimerCount()).toBe(0);

    vi.advanceTimersByTime(60_000);
    expect(roundClock.getSeconds()).toBe(461);
  });

  it("freezes on the time of the last phase when the end carries no time", () => {
    const { roundClock } = run();
    const data = round(ROUND_7, 7, { phase: "finished", finished_at: null });
    ingest(store, [
      opened(1),
      event(2, { type: "round.finished", data }, { at: clock(95) }),
    ]);

    vi.advanceTimersByTime(10_000);

    expect(stoppedAt(store.getState().rounds[ROUND_7])).toBe(
      Date.parse(clock(95)),
    );
    expect(roundClock.getSeconds()).toBe(95);
  });

  it("times the round it was given, not the one being played", () => {
    const { roundClock } = run();
    ingest(store, [opened(1), finished(30)]);

    ingest(store, [
      event(
        31,
        {
          type: "round.opened",
          data: round(ROUND_8, 8, { opened_at: clock(40) }),
        },
        { roundId: ROUND_8, at: clock(40) },
      ),
    ]);
    vi.advanceTimersByTime(5000);

    expect(roundClock.getSeconds()).toBe(30);
  });

  it("stops everything when nothing listens any more", () => {
    const { leave } = run();
    ingest(store, [opened(1)]);
    expect(vi.getTimerCount()).toBe(1);

    leave();

    expect(vi.getTimerCount()).toBe(0);
    ingest(store, [slo(2, 120, { at: clock(50) })]);
    expect(vi.getTimerCount()).toBe(0);
  });
});
