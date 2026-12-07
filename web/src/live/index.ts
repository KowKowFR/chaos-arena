// The live event store: the referee's stream as state the screens can read.
//
// Screens import from here: `useLive` with a selector for what they show.
// The wire contract is in `contract.ts`, the shape and the retention rules of
// the state in `state.ts`, the reconnection policy in `connection.ts`.
export { reconnectLive, useLive } from "./useLive.ts";
export * from "./selectors.ts";
export { liveStore, ingest } from "./store.ts";
export type {
  ConnectionState,
  ConnectionStatus,
  LiveState,
  LiveStore,
} from "./store.ts";
export type {
  AgentLive,
  DiagnosisLive,
  LlmCall,
  PhaseEntry,
  RoundLive,
  SloPoint,
  StreamGap,
  ToolCallLive,
  UsageTotals,
} from "./state.ts";
export type { LiveEvent } from "./contract.ts";
