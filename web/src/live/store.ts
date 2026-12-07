import { createStore, type StoreApi } from "zustand/vanilla";
import type { LiveEvent } from "./contract.ts";
import { applyEvents, emptyLiveData, type LiveData } from "./state.ts";

/**
 * State of the link to the referee, for the live badge.
 *
 * - `connecting`: the first connection is being opened.
 * - `open`: the stream is established.
 * - `reconnecting`: the stream was lost; waiting for, or making, a new attempt.
 * - `closed`: nothing uses the stream.
 */
export type ConnectionStatus =
  "connecting" | "open" | "reconnecting" | "closed";

export type ConnectionState = {
  status: ConnectionStatus;
  /** Attempts that failed since the stream was last established. */
  failures: number;
  /** When the next attempt starts (`Date.now()` clock), while waiting for it. */
  retryAt: number | null;
};

export type LiveState = LiveData & { connection: ConnectionState };

export type LiveStore = StoreApi<LiveState>;

export function initialLiveState(): LiveState {
  return {
    ...emptyLiveData(),
    connection: { status: "closed", failures: 0, retryAt: null },
  };
}

export function createLiveStore(): LiveStore {
  return createStore<LiveState>()(initialLiveState);
}

/**
 * Applies a batch of events in one store update, however many there are:
 * subscribers are notified once.
 */
export function ingest(store: LiveStore, events: readonly LiveEvent[]): void {
  if (events.length > 0) {
    // Merged into the state: `connection` is not the business of the events.
    store.setState((state) => applyEvents(state, events));
  }
}

/** The store behind `useLive`: one per page, shared by every screen. */
export const liveStore: LiveStore = createLiveStore();
