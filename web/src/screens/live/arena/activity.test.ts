import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ROUND_8,
  attack,
  opened,
  pricedUsage,
  score,
  slo,
  text,
  toolCall,
  toolResult,
} from "../../../live/fixtures.ts";
import { ingest, liveStore } from "../../../live/index.ts";
import {
  createLiveStore,
  initialLiveState,
  type LiveStore,
} from "../../../live/store.ts";
import { ACTIVE_MS, createActivitySignal, useIsActive } from "./activity.ts";

let store: LiveStore;

beforeEach(() => {
  vi.useFakeTimers();
  store = createLiveStore();
  ingest(store, [opened(1), text(2, "red", "Written before.")]);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("createActivitySignal", () => {
  it("does not count what was there before it listened", () => {
    const signal = createActivitySignal("red", store);
    const stop = signal.subscribe(() => {});

    expect(signal.getSnapshot()).toBe(false);
    stop();
  });

  it.each([
    ["a text", text(3, "blue", "Which service?")],
    ["a model call", pricedUsage(3, "blue", 100)],
    ["a tool call", toolCall(3, "call-3")],
  ])("is on after %s of the side, off after a silence", (_name, event) => {
    const signal = createActivitySignal("blue", store);
    const listener = vi.fn();
    const stop = signal.subscribe(listener);

    ingest(store, [event]);
    expect(signal.getSnapshot()).toBe(true);

    vi.advanceTimersByTime(ACTIVE_MS - 1);
    expect(signal.getSnapshot()).toBe(true);
    vi.advanceTimersByTime(1);
    expect(signal.getSnapshot()).toBe(false);
    expect(listener).toHaveBeenCalledTimes(2);
    stop();
  });

  it("counts a tool result, and keeps the side active while events follow", () => {
    ingest(store, [toolCall(3, "call-3")]);
    const signal = createActivitySignal("blue", store);
    const stop = signal.subscribe(() => {});

    ingest(store, [toolResult(4, "call-3")]);
    expect(signal.getSnapshot()).toBe(true);
    vi.advanceTimersByTime(ACTIVE_MS - 500);
    ingest(store, [pricedUsage(5, "blue", 100)]);
    vi.advanceTimersByTime(ACTIVE_MS - 500);
    expect(signal.getSnapshot()).toBe(true);
    stop();
  });

  it("counts Red's attack for Red, not for Blue", () => {
    const red = createActivitySignal("red", store);
    const blue = createActivitySignal("blue", store);
    const stops = [red.subscribe(() => {}), blue.subscribe(() => {})];

    ingest(store, [attack(3)]);

    expect(red.getSnapshot()).toBe(true);
    expect(blue.getSnapshot()).toBe(false);
    stops.forEach((stop) => stop());
  });

  it("ignores the other side and the events of the round", () => {
    const signal = createActivitySignal("red", store);
    const stop = signal.subscribe(() => {});

    ingest(store, [
      text(3, "blue", "Blue writes."),
      slo(4, 120),
      score(5, 20, 558),
      toolCall(6, "call-6"),
    ]);

    expect(signal.getSnapshot()).toBe(false);
    stop();
  });

  it("counts what a new round opens with, and stops with the old round", () => {
    const signal = createActivitySignal("red", store);
    const stop = signal.subscribe(() => {});
    ingest(store, [text(3, "red", " More.")]);
    expect(signal.getSnapshot()).toBe(true);

    ingest(store, [opened(4, ROUND_8, 8)]);
    expect(signal.getSnapshot()).toBe(false);

    ingest(store, [
      opened(5, "round-9", 9),
      pricedUsage(6, "red", 100, "round-9"),
    ]);
    expect(signal.getSnapshot()).toBe(true);
    stop();
  });

  it("leaves no timer and no subscription behind when nobody listens", () => {
    const subscribe = vi.spyOn(store, "subscribe");
    const signal = createActivitySignal("red", store);
    const stop = signal.subscribe(() => {});
    ingest(store, [text(3, "red", " More.")]);
    expect(vi.getTimerCount()).toBe(1);

    stop();

    expect(vi.getTimerCount()).toBe(0);
    expect(signal.getSnapshot()).toBe(false);
    // Nothing listens to the store any more: a new event changes nothing.
    ingest(store, [text(4, "red", " Again.")]);
    expect(signal.getSnapshot()).toBe(false);
    expect(subscribe).toHaveBeenCalledTimes(1);
  });
});

describe("useIsActive", () => {
  it("re-renders when the side starts and stops, not on every event", () => {
    liveStore.setState(initialLiveState(), true);
    ingest(liveStore, [opened(1)]);
    let renders = 0;
    const { result, unmount } = renderHook(() => {
      renders += 1;
      return useIsActive("blue");
    });
    const before = renders;

    act(() => ingest(liveStore, [text(2, "blue", "One.")]));
    act(() => ingest(liveStore, [text(3, "blue", " Two.")]));
    expect(result.current).toBe(true);
    act(() => {
      vi.advanceTimersByTime(ACTIVE_MS);
    });

    expect(result.current).toBe(false);
    expect(renders - before).toBe(2);
    unmount();
    liveStore.setState(initialLiveState(), true);
  });
});
