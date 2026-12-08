import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ROUND_8, opened, text } from "../../../live/fixtures.ts";
import { ingest } from "../../../live/index.ts";
import { createLiveStore, type LiveStore } from "../../../live/store.ts";
import { TICK_MS, type Reasoning } from "./reasoning.ts";
import { createReasoningFeed } from "./reasoningFeed.ts";

/** What the terminal shows: the typed lines, the current one cut. */
function shown(state: Reasoning): string[] {
  return state.lines
    .slice(0, state.cursor + 1)
    .map((line, index) =>
      index === state.cursor ? line.text.slice(0, state.chars) : line.text,
    );
}

let store: LiveStore;

beforeEach(() => {
  vi.useFakeTimers();
  store = createLiveStore();
  ingest(store, [opened(1)]);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("createReasoningFeed", () => {
  it("shows what the store held at once, without a timer", () => {
    ingest(store, [text(2, "blue", "All green.\nWatching")]);

    const feed = createReasoningFeed("blue", store);
    const stop = feed.subscribe(() => {});

    expect(shown(feed.getSnapshot())).toEqual(["All green.", "Watching"]);
    expect(vi.getTimerCount()).toBe(0);
    stop();
  });

  it("types what arrives, a few characters per tick, then stops its timer", () => {
    const feed = createReasoningFeed("blue", store);
    const stop = feed.subscribe(() => {});

    ingest(store, [text(2, "blue", "The p95 ")]);
    expect(shown(feed.getSnapshot())).toEqual([]);
    expect(vi.getTimerCount()).toBe(1);

    vi.advanceTimersByTime(TICK_MS);
    expect(shown(feed.getSnapshot())).toEqual(["The"]);

    // More text while typing: it joins the same line.
    ingest(store, [text(3, "blue", "is high.\n")]);
    vi.advanceTimersByTime(TICK_MS);
    expect(shown(feed.getSnapshot())).toEqual(["The p9"]);

    vi.advanceTimersByTime(10 * TICK_MS);
    expect(shown(feed.getSnapshot())).toEqual(["The p95 is high."]);
    expect(vi.getTimerCount()).toBe(0);
    stop();
  });

  it("tells its listeners once per tick at most", () => {
    const feed = createReasoningFeed("blue", store);
    const listener = vi.fn();
    const stop = feed.subscribe(listener);

    // Three store updates within one tick.
    ingest(store, [text(2, "blue", "a")]);
    ingest(store, [text(3, "blue", "b")]);
    ingest(store, [text(4, "blue", "c")]);
    expect(listener).not.toHaveBeenCalled();

    vi.advanceTimersByTime(TICK_MS);
    expect(listener).toHaveBeenCalledTimes(1);
    expect(shown(feed.getSnapshot())).toEqual(["abc"]);
    stop();
  });

  it("ignores the other side and the other events of the round", () => {
    const feed = createReasoningFeed("red", store);
    const listener = vi.fn();
    const stop = feed.subscribe(listener);

    ingest(store, [text(2, "blue", "Blue thinks.\n")]);
    vi.advanceTimersByTime(5 * TICK_MS);

    expect(listener).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
    stop();
  });

  it("shows text at once, without a timer, when told to", () => {
    const feed = createReasoningFeed("blue", store);
    const stop = feed.subscribe(() => {});
    ingest(store, [text(2, "blue", "Typed slowly")]);

    feed.setInstant(true);
    expect(shown(feed.getSnapshot())).toEqual(["Typed slowly"]);
    expect(vi.getTimerCount()).toBe(0);

    ingest(store, [text(3, "blue", ", then at once.\n")]);
    expect(shown(feed.getSnapshot())).toEqual(["Typed slowly, then at once."]);
    expect(vi.getTimerCount()).toBe(0);

    feed.setInstant(false);
    ingest(store, [text(4, "blue", "Typed again.")]);
    expect(vi.getTimerCount()).toBe(1);
    stop();
  });

  it("lets go of the store and of its timer when nobody listens", () => {
    const feed = createReasoningFeed("blue", store);
    const listener = vi.fn();
    const stop = feed.subscribe(listener);
    ingest(store, [text(2, "blue", "Half typed when the card goes.")]);
    vi.advanceTimersByTime(TICK_MS);
    listener.mockClear();

    stop();

    expect(vi.getTimerCount()).toBe(0);
    ingest(store, [text(3, "blue", " More.")]);
    vi.advanceTimersByTime(10 * TICK_MS);
    expect(listener).not.toHaveBeenCalled();
  });

  it("does not type after the fact what arrived while nobody listened", () => {
    const feed = createReasoningFeed("blue", store);
    feed.subscribe(() => {})();
    ingest(store, [text(2, "blue", "Received while away.")]);

    const stop = feed.subscribe(() => {});

    expect(shown(feed.getSnapshot())).toEqual(["Received while away."]);
    expect(vi.getTimerCount()).toBe(0);
    stop();
  });

  it("types a new round from its first text, even in the batch that opens it", () => {
    ingest(store, [text(2, "blue", "Round 7 is over.\n")]);
    const feed = createReasoningFeed("blue", store);
    const stop = feed.subscribe(() => {});

    ingest(store, [
      opened(3, ROUND_8, 8),
      text(4, "blue", "All green.", { roundId: ROUND_8 }),
    ]);

    // The previous round is gone at once; the new one is typed.
    expect(feed.getSnapshot().lines.map((line) => line.text)).toEqual([
      "All green.",
    ]);
    expect(shown(feed.getSnapshot())).toEqual([""]);
    vi.advanceTimersByTime(TICK_MS);
    expect(shown(feed.getSnapshot())).toEqual(["All"]);
    stop();
  });

  it("shows nothing while there is no round", () => {
    const feed = createReasoningFeed("blue", createLiveStore());
    const stop = feed.subscribe(() => {});

    expect(feed.getSnapshot().lines).toEqual([]);
    expect(vi.getTimerCount()).toBe(0);
    stop();
  });
});
