/**
 * The link to the referee's live stream: one `EventSource` at a time, replaced
 * after every failure, feeding the store in batches.
 *
 * The browser's own retry is not used. It gives up for good when the server
 * answers with an HTTP error or another content type, which is exactly what a
 * proxy in front of a restarting referee does. Every error therefore closes
 * the `EventSource`, and a new one is opened after a backoff, from the last
 * position applied (`contract.ts`).
 */
import {
  LIVE_EVENT_TYPES,
  LIVE_STREAM_PATH,
  PING_EVENT,
  PING_INTERVAL_MS,
  liveStreamUrl,
  parseLiveEvent,
  type LiveEvent,
} from "./contract.ts";
import { ingest, type ConnectionState, type LiveStore } from "./store.ts";

/**
 * Events wait this long before they reach the store, which is therefore
 * updated 10 times per second at most whatever the rate of the stream
 * (design/DESIGN.md §5).
 */
export const FLUSH_INTERVAL_MS = 100;

/** Wait before the first retry; doubles after every failed attempt. */
export const RETRY_BASE_MS = 500;

/** Longest wait between two attempts. */
export const RETRY_MAX_MS = 10_000;

/**
 * Longest wait for the server to answer a connection attempt. Past that the
 * attempt counts as failed: `EventSource` itself would wait for ever.
 */
export const CONNECT_TIMEOUT_MS = 15_000;

/**
 * Silence, on a stream that sends heartbeats, after which the connection is
 * considered dead: three heartbeats missed.
 */
export const STALL_TIMEOUT_MS = 3 * PING_INTERVAL_MS;

/**
 * Reconnections that may fail to fill a gap before gaps stop triggering one:
 * past that, the holes are how the referee numbers its events.
 */
export const MAX_UNFILLED_RESYNCS = 3;

/**
 * Wait before the attempt that follows `failures` failed ones: exponential,
 * capped, with the upper half drawn at random so that the spectators of a
 * restarted referee do not all come back at the same instant.
 */
export function retryDelayMs(
  failures: number,
  random: () => number = Math.random,
): number {
  const ceiling = Math.min(RETRY_MAX_MS, RETRY_BASE_MS * 2 ** failures);
  return Math.round(ceiling * (0.5 + 0.5 * random()));
}

/** The part of `EventSource` the connection uses. */
export type EventSourceLike = {
  addEventListener(type: string, listener: (event: Event) => void): void;
  close(): void;
};

export type LiveConnectionOptions = {
  store: LiveStore;
  /** Path or URL of the stream. Defaults to `/api/live` on the app's origin. */
  path?: string;
  /** Opens the stream. Defaults to the browser's `EventSource`. */
  createEventSource?: (url: string) => EventSourceLike;
  /** Source of the retry jitter, in `[0, 1)`. Defaults to `Math.random`. */
  random?: () => number;
};

export type LiveConnection = {
  /**
   * Declares a user of the stream, opening it for the first one. Returns the
   * function that ends this use; the stream is closed with the last one.
   */
  acquire(): () => void;
  /** Drops the current connection or wait and connects again right away. */
  reconnect(): void;
};

type Timer = ReturnType<typeof setTimeout>;

export function createLiveConnection(
  options: LiveConnectionOptions,
): LiveConnection {
  const {
    store,
    path = LIVE_STREAM_PATH,
    createEventSource = (url) => new EventSource(url),
    random = Math.random,
  } = options;

  let users = 0;
  let source: EventSourceLike | null = null;
  let failures = 0;
  let retryTimer: Timer | undefined;
  let flushTimer: Timer | undefined;
  /** Fails a connection that does not open, or that went silent. */
  let watchdog: Timer | undefined;
  /** Whether the current connection has sent a heartbeat. */
  let heartbeats = false;
  let pending: LiveEvent[] = [];
  /** Highest `seq` waiting in `pending`. */
  let pendingSeq: number | null = null;
  /** Position from which a gap already triggered a reconnection. */
  let resyncedAfter: number | null = null;
  let unfilledResyncs = 0;

  function setConnection(connection: ConnectionState): void {
    store.setState({ connection });
  }

  /** Highest `seq` received so far, applied or about to be. */
  function position(): number | null {
    const applied = store.getState().lastSeq;
    if (applied === null || pendingSeq === null) {
      return applied ?? pendingSeq;
    }
    return Math.max(applied, pendingSeq);
  }

  function flush(): void {
    clearTimeout(flushTimer);
    flushTimer = undefined;
    const events = pending;
    pending = [];
    pendingSeq = null;
    ingest(store, events);
  }

  function disconnect(): void {
    clearTimeout(retryTimer);
    clearTimeout(watchdog);
    retryTimer = undefined;
    watchdog = undefined;
    source?.close();
    source = null;
  }

  function failAfter(silence: number): void {
    clearTimeout(watchdog);
    watchdog = setTimeout(fail, silence);
  }

  function connect(status: "connecting" | "reconnecting"): void {
    disconnect();
    // Apply what was received, so that the new connection resumes after it.
    flush();
    setConnection({ status, failures, retryAt: null });
    heartbeats = false;

    let opened: EventSourceLike;
    try {
      opened = createEventSource(liveStreamUrl(store.getState().lastSeq, path));
    } catch {
      // No `EventSource`, or a URL it refuses: retried like any failure.
      fail();
      return;
    }
    source = opened;
    failAfter(CONNECT_TIMEOUT_MS);

    // An event queued by a connection that has been replaced is not ours.
    const current =
      <T extends Event>(listener: (event: T) => void) =>
      (event: Event) => {
        if (source === opened) {
          listener(event as T);
        }
      };

    opened.addEventListener(
      "open",
      current(() => {
        failures = 0;
        clearTimeout(watchdog);
        watchdog = undefined;
        setConnection({ status: "open", failures, retryAt: null });
      }),
    );
    opened.addEventListener("error", current(fail));
    opened.addEventListener(
      PING_EVENT,
      current(() => {
        heartbeats = true;
        failAfter(STALL_TIMEOUT_MS);
      }),
    );
    const onMessage = current<MessageEvent>((message) => {
      if (heartbeats) {
        failAfter(STALL_TIMEOUT_MS);
      }
      receive(message.data);
    });
    for (const type of ["message", ...LIVE_EVENT_TYPES]) {
      opened.addEventListener(type, onMessage);
    }
  }

  /** The connection was lost or could not be made: try again later. */
  function fail(): void {
    disconnect();
    const delay = retryDelayMs(failures, random);
    failures += 1;
    setConnection({
      status: "reconnecting",
      failures,
      retryAt: Date.now() + delay,
    });
    retryTimer = setTimeout(() => connect("reconnecting"), delay);
  }

  /**
   * Whether to answer a gap after `after` with a reconnection from there.
   * Once per position: a gap that is still there afterwards is let through,
   * and recorded by the store.
   */
  function shouldResync(after: number): boolean {
    if (unfilledResyncs >= MAX_UNFILLED_RESYNCS) {
      return false;
    }
    if (resyncedAfter === after) {
      unfilledResyncs += 1;
      return false;
    }
    resyncedAfter = after;
    return true;
  }

  function receive(raw: unknown): void {
    const event = parseLiveEvent(raw);
    if (event === null) {
      return;
    }
    const last = position();
    if (last !== null && event.seq > last + 1 && shouldResync(last)) {
      connect("reconnecting");
      return;
    }
    pending.push(event);
    pendingSeq = Math.max(event.seq, pendingSeq ?? event.seq);
    flushTimer ??= setTimeout(flush, FLUSH_INTERVAL_MS);
  }

  function start(): void {
    failures = 0;
    resyncedAfter = null;
    unfilledResyncs = 0;
    connect("connecting");
  }

  function stop(): void {
    disconnect();
    flush();
    setConnection({ status: "closed", failures: 0, retryAt: null });
  }

  return {
    acquire() {
      users += 1;
      if (users === 1) {
        start();
      }
      let released = false;
      return () => {
        if (released) {
          return;
        }
        released = true;
        users -= 1;
        if (users === 0) {
          stop();
        }
      };
    },
    reconnect() {
      if (users > 0) {
        start();
      }
    },
  };
}
