import type { ConnectionStatus } from "../../../live/index.ts";
import type { Phase } from "../../../types/index.ts";

/**
 * What the header says about the stream and the round:
 * - `connecting`: the first connection is being opened;
 * - `reconnecting`: there is no connection, the screen shows what it last
 *   received (nothing, when the referee was never reached);
 * - `waiting`: connected, no round yet;
 * - `live`: a round is being played;
 * - `finished`: the last round is over, the next one has not opened.
 */
export type LiveStatus =
  "connecting" | "reconnecting" | "waiting" | "live" | "finished";

/**
 * The connection decides first: while it is down, what the store holds may
 * be stale, and saying "Live" over it would be a lie.
 */
export function liveStatus(
  connection: ConnectionStatus,
  hasRound: boolean,
  phase: Phase | null,
): LiveStatus {
  if (connection === "reconnecting") {
    return "reconnecting";
  }
  // `closed` only lasts until the screen has opened the stream.
  if (connection !== "open") {
    return "connecting";
  }
  if (!hasRound) {
    return "waiting";
  }
  return phase === "finished" ? "finished" : "live";
}
