import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  CONNECT_TIMEOUT_MS,
  FLUSH_INTERVAL_MS,
  MAX_UNFILLED_RESYNCS,
  RETRY_BASE_MS,
  RETRY_MAX_MS,
  STALL_TIMEOUT_MS,
  createLiveConnection,
  retryDelayMs,
  type LiveConnection,
} from "./connection.ts";
import { FakeEventSource } from "./fakeEventSource.ts";
import {
  ROUND_7,
  ROUND_8,
  clock,
  event,
  opened,
  round,
  score,
  slo,
  text,
} from "./fixtures.ts";
import { createLiveStore, type LiveStore } from "./store.ts";

let store: LiveStore;
let connection: LiveConnection;

/** The connection opened last. */
function source(): FakeEventSource {
  return FakeEventSource.latest;
}

function urls(): string[] {
  return FakeEventSource.instances.map((instance) => instance.url);
}

function flush(): void {
  vi.advanceTimersByTime(FLUSH_INTERVAL_MS);
}

function blueText(): string {
  return store.getState().rounds[ROUND_7]?.agents.blue.text ?? "";
}

function status() {
  return store.getState().connection.status;
}

beforeEach(() => {
  vi.useFakeTimers();
  FakeEventSource.instances = [];
  store = createLiveStore();
  connection = createLiveConnection({
    store,
    createEventSource: (url) => new FakeEventSource(url),
    // No jitter: every wait is the full delay.
    random: () => 1,
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("retryDelayMs", () => {
  it("doubles from the base up to the cap", () => {
    const delays = [0, 1, 2, 3, 4, 5, 6, 30].map((failures) =>
      retryDelayMs(failures, () => 1),
    );

    expect(delays).toEqual([500, 1000, 2000, 4000, 8000, 10000, 10000, 10000]);
    expect(RETRY_BASE_MS).toBe(500);
    expect(RETRY_MAX_MS).toBe(10_000);
  });

  it("draws the upper half of the delay at random", () => {
    expect(retryDelayMs(2, () => 0)).toBe(1000);
    expect(retryDelayMs(2, () => 0.5)).toBe(1500);
    expect(retryDelayMs(2, () => 1)).toBe(2000);
  });
});

describe("opening the stream", () => {
  it("is closed until something uses it", () => {
    expect(status()).toBe("closed");
    expect(FakeEventSource.instances).toHaveLength(0);
  });

  it("connects without a position, then reports the stream open", () => {
    connection.acquire();

    expect(urls()).toEqual(["/api/live"]);
    expect(status()).toBe("connecting");

    source().open();

    expect(store.getState().connection).toEqual({
      status: "open",
      failures: 0,
      retryAt: null,
    });
  });

  it("applies the events in the order they arrive", () => {
    connection.acquire();
    source().open();

    source().send(opened(1));
    source().send(text(2, "blue", "The p95 "));
    source().send(text(3, "blue", "is above 300 ms."));
    flush();

    expect(blueText()).toBe("The p95 is above 300 ms.");
    expect(store.getState().lastSeq).toBe(3);
  });

  it("reads events sent under their dotted SSE name", () => {
    connection.acquire();
    source().open();

    source().send(opened(1), "round.opened");
    source().send(text(2, "blue", "Named."), "agent.text");
    flush();

    expect(blueText()).toBe("Named.");
  });

  it("ignores a message that is not an event", () => {
    connection.acquire();
    source().open();

    source().sendRaw("not json");
    source().sendRaw('{"seq":"1"}');
    source().send(opened(1));
    flush();

    expect(store.getState().lastSeq).toBe(1);
    expect(status()).toBe("open");
  });

  it("uses the path it was given", () => {
    const other = createLiveConnection({
      store,
      path: "http://localhost:8080/api/live",
      createEventSource: (url) => new FakeEventSource(url),
    });

    other.acquire();

    expect(urls()).toEqual(["http://localhost:8080/api/live"]);
  });
});

describe("batching", () => {
  it("holds events back until the flush interval has passed", () => {
    connection.acquire();
    source().open();

    source().send(opened(1));
    source().send(text(2, "blue", "Hello"));
    vi.advanceTimersByTime(FLUSH_INTERVAL_MS - 1);

    expect(store.getState().lastSeq).toBeNull();

    vi.advanceTimersByTime(1);

    expect(blueText()).toBe("Hello");
  });

  it("updates the store once per interval, whatever the event rate", () => {
    connection.acquire();
    source().open();
    const updates = vi.fn();
    store.subscribe(updates);

    // One second of a stream at 200 events per second.
    source().send(opened(1));
    for (let tick = 0; tick < 200; tick += 1) {
      source().send(text(tick + 2, "blue", "x"));
      vi.advanceTimersByTime(5);
    }
    flush();

    expect(blueText()).toHaveLength(200);
    expect(updates.mock.calls.length).toBeLessThanOrEqual(11);
    expect(updates.mock.calls.length).toBeGreaterThanOrEqual(9);
  });

  it("applies a burst of any size in a single update", () => {
    connection.acquire();
    source().open();
    const updates = vi.fn();
    store.subscribe(updates);

    source().send(opened(1));
    for (let seq = 2; seq <= 3000; seq += 1) {
      source().send(seq % 2 === 0 ? text(seq, "blue", "x") : slo(seq, seq));
    }
    flush();

    expect(updates).toHaveBeenCalledTimes(1);
    expect(store.getState().lastSeq).toBe(3000);
  });

  it("leaves no timer running on a quiet stream", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    flush();

    expect(vi.getTimerCount()).toBe(0);
  });
});

describe("reconnection", () => {
  it("replaces a dropped connection and resumes after the last seq applied", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    source().send(text(2, "blue", "Before. "));
    flush();
    const first = source();

    first.drop();

    expect(first.closed).toBe(true);
    expect(status()).toBe("reconnecting");
    expect(store.getState().connection).toEqual({
      status: "reconnecting",
      failures: 1,
      retryAt: Date.now() + 500,
    });
    expect(FakeEventSource.instances).toHaveLength(1);

    vi.advanceTimersByTime(500);

    expect(urls()).toEqual(["/api/live", "/api/live?after=2"]);
    expect(status()).toBe("reconnecting");

    source().open();
    source().send(text(3, "blue", "After."));
    flush();

    expect(status()).toBe("open");
    expect(blueText()).toBe("Before. After.");
    expect(store.getState().gaps).toEqual([]);
  });

  it("resumes after events that were still waiting to be applied", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    source().send(text(2, "blue", "Kept."));

    source().drop();
    vi.advanceTimersByTime(500);

    expect(blueText()).toBe("Kept.");
    expect(source().url).toBe("/api/live?after=2");
  });

  it("retries by itself when the server answers with an HTTP error", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    flush();

    source().drop();
    vi.advanceTimersByTime(500);
    const refused = source();
    refused.failWithHttpError();

    // The browser gave up on this one; the connection did not.
    expect(refused.readyState).toBe(2);
    expect(status()).toBe("reconnecting");
    expect(store.getState().connection.failures).toBe(2);

    vi.advanceTimersByTime(1000);

    expect(FakeEventSource.instances).toHaveLength(3);
    expect(source().url).toBe("/api/live?after=1");
    source().open();
    expect(status()).toBe("open");
  });

  it("waits longer after each failure, up to the cap", () => {
    connection.acquire();
    const waits: number[] = [];

    for (let attempt = 0; attempt < 8; attempt += 1) {
      const failedAt = Date.now();
      source().failWithHttpError();
      const { retryAt } = store.getState().connection;
      waits.push((retryAt ?? 0) - failedAt);
      vi.advanceTimersByTime(waits[attempt] - 1);
      expect(FakeEventSource.instances).toHaveLength(attempt + 1);
      vi.advanceTimersByTime(1);
      expect(FakeEventSource.instances).toHaveLength(attempt + 2);
    }

    expect(waits).toEqual([500, 1000, 2000, 4000, 8000, 10000, 10000, 10000]);
    expect(store.getState().connection.failures).toBe(8);
  });

  it("starts the backoff again once a connection succeeded", () => {
    connection.acquire();
    for (const wait of [500, 1000, 2000]) {
      source().failWithHttpError();
      vi.advanceTimersByTime(wait);
    }

    source().open();

    expect(store.getState().connection).toEqual({
      status: "open",
      failures: 0,
      retryAt: null,
    });

    source().drop();

    expect(store.getState().connection.retryAt).toBe(Date.now() + 500);
    vi.advanceTimersByTime(500);
    expect(FakeEventSource.instances).toHaveLength(5);
  });

  it("retries when the stream cannot even be created", () => {
    let broken = true;
    const fragile = createLiveConnection({
      store,
      random: () => 1,
      createEventSource: (url) => {
        if (broken) {
          throw new Error("EventSource is not defined");
        }
        return new FakeEventSource(url);
      },
    });

    fragile.acquire();

    expect(status()).toBe("reconnecting");

    broken = false;
    vi.advanceTimersByTime(500);
    source().open();

    expect(status()).toBe("open");
  });

  it("survives a referee restart with the state it had", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    source().send(text(2, "blue", "The p95 is above 300 ms. "));
    source().send(score(3, 20, 500));
    flush();
    const before = store.getState().rounds[ROUND_7];

    // The referee goes away: the stream drops, then the proxy in front of it
    // answers 502 until the new process listens.
    source().drop();
    let attempts = 0;
    while (attempts < 6) {
      vi.advanceTimersByTime(RETRY_MAX_MS);
      source().failWithHttpError();
      attempts += 1;
      expect(status()).toBe("reconnecting");
    }
    expect(store.getState().rounds[ROUND_7]).toBe(before);

    // It is back, and replays from before the position it was asked for.
    vi.advanceTimersByTime(RETRY_MAX_MS);
    expect(source().url).toBe("/api/live?after=3");
    source().open();
    source().send(text(2, "blue", "The p95 is above 300 ms. "));
    source().send(score(3, 20, 500));
    source().send(text(4, "blue", "Which service is slow?"));
    source().send(score(5, 60, 540));
    flush();

    const state = store.getState();
    expect(state.connection.status).toBe("open");
    expect(blueText()).toBe("The p95 is above 300 ms. Which service is slow?");
    expect(state.tournament.score).toEqual({ red: 400, blue: 540 });
    expect(state.duplicates).toBe(2);
    expect(state.gaps).toEqual([]);
    expect(state.rounds[ROUND_7].incomplete).toBe(false);
  });

  it("starts over when the referee comes back with another history", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    for (let seq = 2; seq <= 50; seq += 1) {
      source().send(text(seq, "blue", "old "));
    }
    flush();

    source().drop();
    vi.advanceTimersByTime(500);
    expect(source().url).toBe("/api/live?after=50");
    source().open();
    // Its numbering restarted: positions the client already holds, later.
    source().send(
      event(
        1,
        { type: "round.opened", data: round(ROUND_8, 1) },
        { roundId: ROUND_8, at: clock(3600) },
      ),
    );
    source().send(
      text(2, "blue", "new", { roundId: ROUND_8, at: clock(3601) }),
    );
    flush();

    const state = store.getState();
    expect(state.restarts).toBe(1);
    expect(state.roundOrder).toEqual([ROUND_8]);
    expect(state.rounds[ROUND_8].agents.blue.text).toBe("new");
    expect(state.lastSeq).toBe(2);

    source().drop();
    vi.advanceTimersByTime(500);
    expect(source().url).toBe("/api/live?after=2");
  });

  it("connects again right away on a manual reconnect", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    flush();
    for (const wait of [500, 1000, 2000]) {
      source().failWithHttpError();
      vi.advanceTimersByTime(wait);
    }
    source().failWithHttpError();

    connection.reconnect();

    expect(FakeEventSource.instances).toHaveLength(5);
    expect(source().url).toBe("/api/live?after=1");
    expect(store.getState().connection).toEqual({
      status: "connecting",
      failures: 0,
      retryAt: null,
    });
    // The wait that was pending is gone.
    vi.advanceTimersByTime(RETRY_MAX_MS);
    expect(FakeEventSource.instances).toHaveLength(5);
  });
});

describe("gaps", () => {
  it("reconnects once from the last seq, and fills the hole", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    source().send(text(2, "blue", "a"));
    const lagging = source();

    lagging.send(text(5, "blue", "d"));

    expect(lagging.closed).toBe(true);
    expect(status()).toBe("reconnecting");
    expect(source().url).toBe("/api/live?after=2");

    source().open();
    source().send(text(3, "blue", "b"));
    source().send(text(4, "blue", "c"));
    source().send(text(5, "blue", "d"));
    flush();

    expect(blueText()).toBe("abcd");
    expect(store.getState().gaps).toEqual([]);
    expect(store.getState().rounds[ROUND_7].incomplete).toBe(false);
    expect(store.getState().connection.failures).toBe(0);
  });

  it("takes the events as they come when the hole is still there", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    source().send(text(2, "blue", "a"));
    source().send(text(5, "blue", "d"));
    source().open();

    source().send(text(5, "blue", "d"));
    source().send(text(6, "blue", "e"));
    flush();

    expect(FakeEventSource.instances).toHaveLength(2);
    expect(blueText()).toBe("ade");
    expect(store.getState().gaps).toEqual([
      { afterSeq: 2, beforeSeq: 5, at: clock(5) },
    ]);
    expect(store.getState().rounds[ROUND_7].incomplete).toBe(true);
  });

  it("stops reconnecting on gaps when the numbering itself has holes", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));

    // Odd positions only: every event is a gap, never filled.
    let seq = 3;
    for (let hole = 0; hole < MAX_UNFILLED_RESYNCS; hole += 1) {
      source().send(text(seq, "blue", "x"));
      source().open();
      source().send(text(seq, "blue", "x"));
      seq += 2;
    }
    const settled = FakeEventSource.instances.length;
    for (let more = 0; more < 20; more += 1) {
      source().send(text(seq, "blue", "x"));
      seq += 2;
    }
    flush();

    expect(settled).toBe(1 + MAX_UNFILLED_RESYNCS);
    expect(FakeEventSource.instances).toHaveLength(settled);
    expect(blueText()).toHaveLength(MAX_UNFILLED_RESYNCS + 20);
    expect(status()).toBe("open");
  });
});

describe("a connection that goes silent", () => {
  it("is replaced when the server never answers the attempt", () => {
    connection.acquire();
    const hanging = source();

    vi.advanceTimersByTime(CONNECT_TIMEOUT_MS - 1);
    expect(hanging.closed).toBe(false);
    expect(status()).toBe("connecting");

    vi.advanceTimersByTime(1);

    expect(hanging.closed).toBe(true);
    expect(store.getState().connection).toEqual({
      status: "reconnecting",
      failures: 1,
      retryAt: Date.now() + 500,
    });
    vi.advanceTimersByTime(500);
    expect(FakeEventSource.instances).toHaveLength(2);
  });

  it("is not timed out once it has opened", () => {
    connection.acquire();
    source().open();

    vi.advanceTimersByTime(10 * CONNECT_TIMEOUT_MS);

    expect(FakeEventSource.instances).toHaveLength(1);
    expect(status()).toBe("open");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("is replaced when a stream with heartbeats stops sending anything", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));
    source().ping();
    const silent = source();

    vi.advanceTimersByTime(STALL_TIMEOUT_MS - 1);
    expect(silent.closed).toBe(false);

    vi.advanceTimersByTime(1);

    expect(silent.closed).toBe(true);
    expect(status()).toBe("reconnecting");
    vi.advanceTimersByTime(500);
    expect(source().url).toBe("/api/live?after=1");
  });

  it("stays up as long as heartbeats or events keep coming", () => {
    connection.acquire();
    source().open();
    source().ping();

    let seq = 0;
    for (let beat = 0; beat < 10; beat += 1) {
      vi.advanceTimersByTime(STALL_TIMEOUT_MS - 1);
      if (beat % 2 === 0) {
        source().ping();
      } else {
        seq += 1;
        source().send(slo(seq, 120));
      }
    }

    expect(FakeEventSource.instances).toHaveLength(1);
    expect(status()).toBe("open");
  });

  it("is left alone when the referee sends no heartbeat", () => {
    connection.acquire();
    source().open();
    source().send(opened(1));

    vi.advanceTimersByTime(10 * STALL_TIMEOUT_MS);

    expect(FakeEventSource.instances).toHaveLength(1);
    expect(status()).toBe("open");
  });
});

describe("closing the stream", () => {
  it("stays open until its last user is gone", () => {
    const releaseFirst = connection.acquire();
    const releaseSecond = connection.acquire();
    source().open();

    expect(FakeEventSource.instances).toHaveLength(1);

    releaseFirst();
    releaseFirst();

    expect(source().closed).toBe(false);
    expect(status()).toBe("open");

    releaseSecond();

    expect(source().closed).toBe(true);
    expect(status()).toBe("closed");
  });

  it("applies what it had received and leaves no timer behind", () => {
    const release = connection.acquire();
    source().open();
    source().ping();
    source().send(opened(1));
    source().send(text(2, "blue", "Last words."));

    release();

    expect(blueText()).toBe("Last words.");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("cancels a pending retry", () => {
    const release = connection.acquire();
    source().failWithHttpError();

    release();
    vi.advanceTimersByTime(RETRY_MAX_MS);

    expect(FakeEventSource.instances).toHaveLength(1);
    expect(store.getState().connection).toEqual({
      status: "closed",
      failures: 0,
      retryAt: null,
    });
    expect(vi.getTimerCount()).toBe(0);
  });

  it("resumes where it stopped when it is used again", () => {
    const release = connection.acquire();
    source().open();
    source().send(opened(1));
    source().send(text(2, "blue", "a"));
    release();

    connection.acquire();

    expect(status()).toBe("connecting");
    expect(source().url).toBe("/api/live?after=2");
  });

  it("does nothing on a manual reconnect while unused", () => {
    connection.reconnect();

    expect(FakeEventSource.instances).toHaveLength(0);
    expect(status()).toBe("closed");
  });
});
