/**
 * The live stream, as this client consumes it. The referee implements the
 * other side (ROADMAP.md, M3-13).
 *
 * # Request
 *
 * `GET /api/live[?after=<seq>]`, answered with `200` and
 * `Content-Type: text/event-stream`, never buffered or compressed on the way.
 * The headers are sent at once, before there is any event to send: the client
 * gives up on an attempt that has not answered after 15 s.
 *
 * # Messages
 *
 * One Server-Sent Event per stream event, in strictly increasing `seq` order:
 *
 * ```text
 * id: 42
 * data: {"seq":42,"at":"...","round_id":"...","type":"round.phase","data":{...}}
 * ```
 *
 * - `data:` is one `Event` (`crates/common/src/event.rs`) as a JSON object.
 * - `id:` is its `seq`, so clients that rely on the browser's own retry send
 *   it back as `Last-Event-ID`.
 * - No `event:` line. `event: <type>` (the dotted name) is tolerated; the JSON
 *   `type` is what the client reads.
 * - `seq` is consecutive: the event after `n` is `n + 1`.
 *
 * # Where a client starts
 *
 * - `after=<seq>`: every persisted event with a greater `seq`, then the live
 *   ones. `Last-Event-ID: <seq>` means the same; when both are present the
 *   larger wins (a browser retry repeats the URL of the first connection).
 * - No cursor: the round being played from its `round.opened` (the most
 *   recent round when none is being played), then the live events.
 * - A cursor greater than the newest `seq` the referee has comes from another
 *   history (the database was reset): answer as if there were no cursor.
 *
 * # Never skip
 *
 * A subscriber that falls behind (`broadcast` lag) must not silently lose
 * events: refill from the `events` table or close the response, the client
 * comes back with `after`.
 *
 * # Heartbeat (optional)
 *
 * `event: ping` with any `data:` and no `id:`, every {@link PING_INTERVAL_MS}.
 * SSE comments are invisible to `EventSource`, so only a real event lets the
 * client notice a connection that died without being closed.
 *
 * # What this client does
 *
 * - It owns the retry: on any error it closes the `EventSource` and opens a
 *   new one after a backoff, with `after=<last seq applied>`. It therefore
 *   never sends `Last-Event-ID` itself.
 * - Duplicates (`seq` not greater than the last one applied, which includes a
 *   replay from an earlier point and a late out-of-order event) are dropped.
 * - A gap (`seq` greater than the last one plus one) triggers one
 *   reconnection from the last `seq` applied. When the gap is still there
 *   the events are taken as they come, the gap is recorded and the rounds it
 *   touches are flagged incomplete.
 * - An event that reuses a `seq` already applied but happened later than
 *   everything seen so far means the history restarted: the store is emptied
 *   and filled again from that event.
 * - An unknown `type` moves the position forward and changes nothing else.
 */
import type { Event as LiveEvent } from "../types/index.ts";

export type { LiveEvent };

/** Path of the stream on the origin that serves the app. */
export const LIVE_STREAM_PATH = "/api/live";

/** Query parameter that carries the last `seq` the client has applied. */
export const AFTER_PARAM = "after";

/** SSE event name of the heartbeat. */
export const PING_EVENT = "ping";

/** How often the referee is expected to send a heartbeat. */
export const PING_INTERVAL_MS = 15_000;

/** The `type` of every event this build understands. */
export const LIVE_EVENT_TYPES = [
  "round.opened",
  "round.phase",
  "round.finished",
  "red.attack",
  "agent.text",
  "tool.call",
  "tool.result",
  "llm.usage",
  "slo.sample",
  "score.updated",
] as const satisfies readonly LiveEvent["type"][];

/** URL of the stream, resuming after `after` when the client has a position. */
export function liveStreamUrl(
  after: number | null,
  path: string = LIVE_STREAM_PATH,
): string {
  return after === null ? path : `${path}?${AFTER_PARAM}=${after}`;
}

/**
 * Reads the `data:` of one SSE message. Returns `null` when it is not an
 * event envelope (broken JSON, missing or mistyped envelope field).
 *
 * Only the envelope is checked: the content of `data` is trusted to match the
 * generated types, which are verified against the Rust serializer at build
 * time. A `type` unknown to this build is returned as is.
 */
export function parseLiveEvent(raw: unknown): LiveEvent | null {
  if (typeof raw !== "string") {
    return null;
  }
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) {
    return null;
  }
  const { seq, at, round_id, type, data } = value as Record<string, unknown>;
  const isEnvelope =
    Number.isSafeInteger(seq) &&
    typeof at === "string" &&
    typeof round_id === "string" &&
    typeof type === "string" &&
    typeof data === "object" &&
    data !== null;
  return isEnvelope ? (value as LiveEvent) : null;
}
