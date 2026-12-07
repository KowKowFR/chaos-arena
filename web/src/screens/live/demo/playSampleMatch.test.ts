import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { opened } from "../../../live/fixtures.ts";
import {
  ingest,
  selectCurrentRoundId,
  selectRevealedAttack,
  selectToolCalls,
  type LiveStore,
} from "../../../live/index.ts";
import { createLiveStore } from "../../../live/store.ts";
import { LIVE_EVENT_TYPES } from "../../../live/contract.ts";
import { repairStarted } from "../header/phaseTimeline.ts";
import {
  FIRST_SAMPLE_ROUND,
  SAMPLE_PAUSE_MS,
  SAMPLE_TOTAL,
  playSampleMatch,
} from "./playSampleMatch.ts";
import { SAMPLE_ROUND_MS, sampleRound, sampleRoundId } from "./sampleRound.ts";

let store: LiveStore;

const current = () => {
  const state = store.getState();
  return state.rounds[selectCurrentRoundId(state) ?? ""];
};

beforeEach(() => {
  vi.useFakeTimers({ now: Date.UTC(2026, 11, 7, 14, 45, 0) });
  store = createLiveStore();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("sampleRound", () => {
  it("uses every type of event of the stream, in time order", () => {
    const { events } = sampleRound(7, 0, SAMPLE_TOTAL);

    expect(new Set(events.map((event) => event.payload.type))).toEqual(
      new Set(LIVE_EVENT_TYPES),
    );
    expect(events.map((event) => event.atMs)).toEqual(
      events.map((event) => event.atMs).sort((a, b) => a - b),
    );
    expect(events[0].payload.type).toBe("round.opened");
    expect(events.at(-1)?.payload.type).toBe("round.finished");
    expect(events.at(-1)?.atMs).toBe(SAMPLE_ROUND_MS);
  });

  it("adds the points of the round to the total it started from", () => {
    const { events, after } = sampleRound(7, 0, SAMPLE_TOTAL);
    const end = events.at(-1)?.payload;

    expect(after).toEqual({ red: 417, blue: 628 });
    expect(end?.type === "round.finished" && end.data.score).toEqual({
      red: 5,
      blue: 90,
    });
    expect(SAMPLE_TOTAL).toEqual({ red: 412, blue: 538 });
  });
});

describe("playSampleMatch", () => {
  it("opens on round 07 of the mockup, after three rounds already played", () => {
    playSampleMatch(store);

    const state = store.getState();
    expect(state.roundOrder).toEqual([4, 5, 6, 7].map(sampleRoundId));
    expect(current().number).toBe(FIRST_SAMPLE_ROUND);
    expect(current().phase).toBe("open");
    expect(state.tournament.score).toEqual(SAMPLE_TOTAL);
    expect(state.gaps).toEqual([]);
  });

  it("plays the round in real time, through every phase", () => {
    playSampleMatch(store);
    const blueCalls = () =>
      selectToolCalls(current().id, "blue")(store.getState());

    vi.advanceTimersByTime(3000);
    expect(current().phase).toBe("attack");

    vi.advanceTimersByTime(5000);
    expect(current().phase).toBe("in_progress");
    expect(selectRevealedAttack(current().id)(store.getState())).toBeNull();

    // Detection until Blue's first declaration, at 30 s.
    vi.advanceTimersByTime(21_000);
    expect(blueCalls().length).toBeGreaterThan(0);
    expect(repairStarted(blueCalls())).toBe(false);
    vi.advanceTimersByTime(1000);
    expect(repairStarted(blueCalls())).toBe(true);
    expect(current().phase).toBe("in_progress");

    vi.advanceTimersByTime(26_000);
    expect(current().phase).toBe("recovering");

    vi.advanceTimersByTime(24_000);
    expect(current().phase).toBe("finished");
    expect(current().winner).toBe("blue");
    expect(current().incomplete).toBe(false);
    expect(selectRevealedAttack(current().id)(store.getState())).toMatchObject({
      kind: "network_latency",
      target: "tasks",
    });
    expect(store.getState().tournament.score).toEqual({ red: 417, blue: 628 });
  });

  it("goes on with the next round after a pause", () => {
    playSampleMatch(store);

    vi.advanceTimersByTime(SAMPLE_ROUND_MS + SAMPLE_PAUSE_MS - 1);
    expect(current().number).toBe(7);

    vi.advanceTimersByTime(1);
    expect(current().number).toBe(8);
    expect(current().phase).toBe("open");
    expect(store.getState().tournament.score).toEqual({ red: 417, blue: 628 });
  });

  it("starts from an empty store and leaves an empty store", () => {
    ingest(store, [opened(1)]);

    const stop = playSampleMatch(store);
    expect(store.getState().roundOrder).toEqual(
      [4, 5, 6, 7].map(sampleRoundId),
    );

    stop();
    expect(store.getState().roundOrder).toEqual([]);
    expect(store.getState().lastSeq).toBeNull();
    expect(store.getState().tournament.score).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("leaves the state of the connection alone", () => {
    store.setState({
      connection: { status: "reconnecting", failures: 3, retryAt: null },
    });

    playSampleMatch(store)();

    expect(store.getState().connection.status).toBe("reconnecting");
  });
});
