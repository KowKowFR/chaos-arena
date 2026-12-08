import { describe, expect, it } from "vitest";
import type { ConnectionStatus } from "../../../live/index.ts";
import type { Phase } from "../../../types/index.ts";
import { liveStatus, type LiveStatus } from "./liveStatus.ts";

describe("liveStatus", () => {
  it.each<[ConnectionStatus, boolean, Phase | null, LiveStatus]>([
    // Nothing received yet.
    ["closed", false, null, "connecting"],
    ["connecting", false, null, "connecting"],
    ["open", false, null, "waiting"],
    ["reconnecting", false, null, "reconnecting"],
    // A round in flight, in each phase.
    ["open", true, "open", "live"],
    ["open", true, "attack", "live"],
    ["open", true, "in_progress", "live"],
    ["open", true, "recovering", "live"],
    // Joined between two phase changes.
    ["open", true, null, "live"],
    ["open", true, "finished", "finished"],
    // The store still holds a round, the connection does not.
    ["reconnecting", true, "in_progress", "reconnecting"],
    ["reconnecting", true, "finished", "reconnecting"],
    ["connecting", true, "in_progress", "connecting"],
  ])(
    "connection %s, round %s in %s: %s",
    (connection, hasRound, phase, expected) => {
      expect(liveStatus(connection, hasRound, phase)).toBe(expected);
    },
  );

  it.each<[ConnectionStatus, boolean, Phase | null, LiveStatus]>([
    // No round, or the last one over: nothing else will be played.
    ["open", false, null, "stopped"],
    ["open", true, "finished", "stopped"],
    // The end of the round has not reached the stream yet.
    ["open", true, "in_progress", "live"],
    ["open", true, null, "live"],
    // The connection still decides first.
    ["reconnecting", true, "finished", "reconnecting"],
    ["connecting", false, null, "connecting"],
  ])(
    "connection %s, round %s in %s, tournament stopped: %s",
    (connection, hasRound, phase, expected) => {
      expect(liveStatus(connection, hasRound, phase, true)).toBe(expected);
    },
  );
});
