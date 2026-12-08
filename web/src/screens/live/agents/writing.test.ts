import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ROUND_8, opened, slo, text } from "../../../live/fixtures.ts";
import { ingest } from "../../../live/index.ts";
import { createLiveStore, type LiveStore } from "../../../live/store.ts";
import { WRITING_QUIET_MS, createWritingSignal } from "./writing.ts";

let store: LiveStore;

beforeEach(() => {
  vi.useFakeTimers();
  store = createLiveStore();
  ingest(store, [opened(1), text(2, "red", "Written before.")]);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("createWritingSignal", () => {
  it("does not count text that was already there", () => {
    const signal = createWritingSignal("red", store);
    const stop = signal.subscribe(() => {});

    expect(signal.getSnapshot()).toBe(false);
    stop();
  });

  it("is on while text arrives and off after a silence", () => {
    const signal = createWritingSignal("red", store);
    const listener = vi.fn();
    const stop = signal.subscribe(listener);

    ingest(store, [text(3, "red", " More.")]);
    expect(signal.getSnapshot()).toBe(true);

    vi.advanceTimersByTime(WRITING_QUIET_MS - 100);
    ingest(store, [text(4, "red", " Still.")]);
    vi.advanceTimersByTime(WRITING_QUIET_MS - 100);
    expect(signal.getSnapshot()).toBe(true);

    vi.advanceTimersByTime(100);
    expect(signal.getSnapshot()).toBe(false);
    // Told when it changes, not on every piece of text.
    expect(listener).toHaveBeenCalledTimes(2);
    stop();
  });

  it("ignores the other side and the other events", () => {
    const signal = createWritingSignal("red", store);
    const stop = signal.subscribe(() => {});

    ingest(store, [text(3, "blue", "Blue writes."), slo(4, 120)]);

    expect(signal.getSnapshot()).toBe(false);
    stop();
  });

  it("counts the text a new round opens with, and stops with the old round", () => {
    const signal = createWritingSignal("red", store);
    const stop = signal.subscribe(() => {});
    ingest(store, [text(3, "red", " More.")]);
    expect(signal.getSnapshot()).toBe(true);

    ingest(store, [opened(4, ROUND_8, 8)]);
    expect(signal.getSnapshot()).toBe(false);

    ingest(store, [
      opened(5, "round-9", 9),
      text(6, "red", "Hi.", { roundId: "round-9" }),
    ]);
    expect(signal.getSnapshot()).toBe(true);
    stop();
  });

  it("leaves no timer behind when nobody listens", () => {
    const signal = createWritingSignal("red", store);
    const stop = signal.subscribe(() => {});
    ingest(store, [text(3, "red", " More.")]);
    expect(vi.getTimerCount()).toBe(1);

    stop();

    expect(vi.getTimerCount()).toBe(0);
    expect(signal.getSnapshot()).toBe(false);
  });
});
