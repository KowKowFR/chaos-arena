import type { ConnectionStatus } from "../../../live/index.ts";
import type { Phase } from "../../../types/index.ts";

/**
 * What the header says about the stream and the round:
 * - `connecting`: the first connection is being opened;
 * - `reconnecting`: there is no connection, the screen shows what it last
 *   received (nothing, when the referee was never reached);
 * - `waiting`: connected, no round yet;
 * - `live`: a round is being played;
 * - `finished`: the last round is over, the next one has not opened;
 * - `stopped`: the latest tournament was stopped, and no round is played:
 *   no other round will open.
 */
export type LiveStatus =
  "connecting" | "reconnecting" | "waiting" | "live" | "finished" | "stopped";

/**
 * The connection decides first: while it is down, what the store holds may
 * be stale, and saying "Live" over it would be a lie.
 *
 * `stopped` says whether the latest tournament is stopped, as the API says.
 * A round the stream still shows in play is shown as such until the stream
 * delivers its end.
 */
export function liveStatus(
  connection: ConnectionStatus,
  hasRound: boolean,
  phase: Phase | null,
  stopped = false,
): LiveStatus {
  if (connection === "reconnecting") {
    return "reconnecting";
  }
  // `closed` only lasts until the screen has opened the stream.
  if (connection !== "open") {
    return "connecting";
  }
  const over = !hasRound || phase === "finished";
  if (stopped && over) {
    return "stopped";
  }
  if (!hasRound) {
    return "waiting";
  }
  return phase === "finished" ? "finished" : "live";
}
