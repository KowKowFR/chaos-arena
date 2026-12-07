import { useEffect } from "react";
import { useStore } from "zustand";
import { createLiveConnection } from "./connection.ts";
import { selectConnectionStatus } from "./selectors.ts";
import { liveStore, type ConnectionStatus, type LiveState } from "./store.ts";

const connection = createLiveConnection({ store: liveStore });

/**
 * Reads the live stream of the referee.
 *
 * The stream is opened by the first component that calls the hook and closed
 * when the last one unmounts. In between it reconnects on its own, resuming
 * where it stopped, so a restart of the referee needs no page reload.
 *
 * Without an argument, returns the connection status for the live badge.
 * With a selector from `selectors.ts`, returns what it reads, and the
 * component re-renders only when that value changes:
 *
 * ```tsx
 * const status = useLive();
 * const roundId = useLive(selectCurrentRoundId);
 * const text = useLive(selectAgentText(roundId, "blue"));
 * ```
 *
 * A selector written inline must return a primitive or an object the store
 * holds, not a new object or array on every call.
 */
export function useLive(): ConnectionStatus;
export function useLive<T>(selector: (state: LiveState) => T): T;
export function useLive<T>(
  selector?: (state: LiveState) => T,
): T | ConnectionStatus {
  useEffect(() => connection.acquire(), []);
  const read: (state: LiveState) => T | ConnectionStatus =
    selector ?? selectConnectionStatus;
  return useStore(liveStore, read);
}

/**
 * Drops the current connection, or the wait before the next attempt, and
 * connects again right away. Does nothing while no component uses the stream.
 */
export function reconnectLive(): void {
  connection.reconnect();
}
