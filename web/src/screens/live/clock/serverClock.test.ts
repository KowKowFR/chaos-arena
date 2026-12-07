import { describe, expect, it, vi } from "vitest";
import { clock, opened, slo } from "../../../live/fixtures.ts";
import { ingest } from "../../../live/index.ts";
import { createLiveStore, initialLiveState } from "../../../live/store.ts";
import { createServerClock, fresherAnchor } from "./serverClock.ts";

const T0 = Date.parse(clock(0));

/** A store, the clock that follows it and the local clock the test moves. */
function setup() {
  const store = createLiveStore();
  const local = { ms: 5000 };
  const server = createServerClock(store, () => local.ms);
  return { store, local, server };
}

describe("fresherAnchor", () => {
  it("takes the first anchor it is given", () => {
    const anchor = { serverMs: 1000, localMs: 10 };

    expect(fresherAnchor(null, anchor)).toBe(anchor);
  });

  it("keeps the anchor that places the referee's clock the latest", () => {
    const fast = { serverMs: 1000, localMs: 10 };
    // Happened 500 ms later, received 900 ms later: it was 400 ms slower.
    const slow = { serverMs: 1500, localMs: 910 };
    // Happened 500 ms later, received 450 ms later: it was 50 ms faster.
    const faster = { serverMs: 1500, localMs: 460 };

    expect(fresherAnchor(fast, slow)).toBe(fast);
    expect(fresherAnchor(fast, faster)).toBe(faster);
  });
});

describe("createServerClock", () => {
  it("falls back on the browser's clock before the first event", () => {
    vi.useFakeTimers({ now: 1234 });
    try {
      expect(setup().server.now()).toBe(1234);
    } finally {
      vi.useRealTimers();
    }
  });

  it("starts from the time of the newest event and runs on local time", () => {
    const { store, local, server } = setup();

    ingest(store, [opened(1)]);
    expect(server.now()).toBe(T0 + 1000);

    local.ms += 2500;
    expect(server.now()).toBe(T0 + 3500);
  });

  it("does not depend on what the browser's clock says", () => {
    vi.useFakeTimers({ now: T0 + 3_600_000 });
    try {
      const { store, server } = setup();

      ingest(store, [opened(1)]);

      expect(server.now()).toBe(T0 + 1000);
    } finally {
      vi.useRealTimers();
    }
  });

  it("moves forward when an event shows that more time has passed", () => {
    const { store, local, server } = setup();
    ingest(store, [opened(1)]);

    // 2 s went by locally, and the referee says 3 s did.
    local.ms += 2000;
    ingest(store, [slo(4, 120)]);

    expect(server.now()).toBe(T0 + 4000);
  });

  it("is not pulled back by an event that took long to arrive", () => {
    const { store, local, server } = setup();
    ingest(store, [opened(1)]);

    // 5 s went by locally; this event is 2 s old when it arrives.
    local.ms += 5000;
    ingest(store, [slo(4, 120)]);

    expect(server.now()).toBe(T0 + 6000);
  });

  it("is not pulled back by a round replayed on connection", () => {
    const { store, local, server } = setup();
    // One batch: a round opened a minute ago, up to its newest event.
    ingest(store, [opened(1), slo(2, 120, { at: clock(60) })]);
    expect(server.now()).toBe(T0 + 60_000);

    local.ms += 1000;
    expect(server.now()).toBe(T0 + 61_000);
  });

  it("tells its listeners when the estimate is corrected, and only then", () => {
    const { store, local, server } = setup();
    const listener = vi.fn();
    const leave = server.subscribe(listener);

    ingest(store, [opened(1)]);
    expect(listener).toHaveBeenCalledTimes(1);

    // On time: the estimate stands.
    local.ms += 1000;
    ingest(store, [slo(2, 120)]);
    expect(listener).toHaveBeenCalledTimes(1);

    // The referee is ahead of the estimate: corrected.
    ingest(store, [slo(3, 120, { at: clock(9) })]);
    expect(listener).toHaveBeenCalledTimes(2);

    leave();
    ingest(store, [slo(4, 120, { at: clock(30) })]);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it("forgets the estimate when the store is emptied", () => {
    const { store, local, server } = setup();
    ingest(store, [opened(1)]);
    store.setState(initialLiveState(), true);

    // Another history, an hour earlier on the referee's clock.
    local.ms += 1000;
    ingest(store, [rewind(opened(1))]);

    expect(server.now()).toBe(T0 + 1000 - 3_600_000);
  });
});

/** The same event an hour earlier. */
function rewind<T extends { at: string }>(original: T): T {
  return {
    ...original,
    at: new Date(Date.parse(original.at) - 3_600_000).toISOString(),
  };
}
