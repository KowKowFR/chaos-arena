import { vi } from "vitest";
import type { LiveEvent } from "./contract.ts";

type Listener = (event: Event) => void;

/**
 * An `EventSource` the test drives: jsdom has none. Every instance records
 * its URL and delivers only what the test sends, and nothing once closed,
 * like the real one.
 */
export class FakeEventSource {
  /** Every connection opened since `installFakeEventSource`, oldest first. */
  static instances: FakeEventSource[] = [];

  /** The connection opened last. */
  static get latest(): FakeEventSource {
    const latest = FakeEventSource.instances.at(-1);
    if (latest === undefined) {
      throw new Error("no EventSource was opened");
    }
    return latest;
  }

  readonly url: string;
  readyState: 0 | 1 | 2 = 0;
  private readonly listeners = new Map<string, Set<Listener>>();

  constructor(url: string | URL) {
    this.url = String(url);
    FakeEventSource.instances.push(this);
  }

  get closed(): boolean {
    return this.readyState === 2;
  }

  addEventListener(type: string, listener: Listener): void {
    const listeners = this.listeners.get(type) ?? new Set();
    listeners.add(listener);
    this.listeners.set(type, listeners);
  }

  close(): void {
    this.readyState = 2;
  }

  /** The server answered `200` with an event stream. */
  open(): void {
    this.dispatch(new Event("open"), 1);
  }

  /** One stream event, as a `message` or under the SSE event name `name`. */
  send(event: LiveEvent, name = "message"): void {
    this.sendRaw(JSON.stringify(event), name);
  }

  /** One SSE message with `data` exactly as given. */
  sendRaw(data: string, name = "message"): void {
    this.dispatch(new MessageEvent(name, { data }), this.readyState);
  }

  /** The heartbeat of the referee. */
  ping(): void {
    this.sendRaw("", "ping");
  }

  /**
   * The connection dropped, or could not be made. The browser would retry
   * this one by itself.
   */
  drop(): void {
    this.dispatch(new Event("error"), 0);
  }

  /**
   * The server answered with an HTTP error (or with something that is not an
   * event stream). The browser gives up: no retry of its own follows.
   */
  failWithHttpError(): void {
    this.dispatch(new Event("error"), 2);
  }

  private dispatch(event: Event, readyState: 0 | 1 | 2): void {
    if (this.closed) {
      return;
    }
    this.readyState = readyState;
    this.listeners.get(event.type)?.forEach((listener) => listener(event));
  }
}

/**
 * Replaces the global `EventSource` with {@link FakeEventSource} and forgets
 * earlier instances. `vi.unstubAllGlobals()` removes it.
 */
export function installFakeEventSource(): typeof FakeEventSource {
  FakeEventSource.instances = [];
  vi.stubGlobal("EventSource", FakeEventSource);
  return FakeEventSource;
}
