import type { Side } from "../../types/index.ts";

/** One model a side can play with, as the model list of the referee describes it. */
export interface ModelInfo {
  /** Identifier sent in the tournament configuration. */
  id: string;
  /** Adapter that runs the model: the Claude API client or the Ollama adapter. */
  provider: "claude" | "ollama";
  /** Relative speed, from 1 (slowest) to 3 (fastest). */
  speed: 1 | 2 | 3;
}

/**
 * The models offered on the screen, in display order.
 *
 * Static for now, shaped like the answer `GET /api/models` could give: the
 * API layer replaces this list with the fetched one. Names, badges and
 * descriptions are product copy and live in the i18n messages, keyed by id.
 */
export const models = [
  { id: "claude-opus-5-5", provider: "claude", speed: 1 },
  { id: "claude-sonnet-5-5", provider: "claude", speed: 2 },
  { id: "claude-haiku-5-5", provider: "claude", speed: 3 },
  { id: "claude-fable-5-2", provider: "claude", speed: 1 },
  { id: "ollama", provider: "ollama", speed: 1 },
] as const satisfies readonly ModelInfo[];

export type ModelId = (typeof models)[number]["id"];

/**
 * The rule-based opponent of each side, used to measure what the AI of that
 * side is worth: Red draws a random fault, Blue follows a fixed runbook.
 */
export const baselines = {
  red: "random",
  blue: "runbook",
} as const satisfies Record<Side, string>;

export type BaselineId<S extends Side = Side> = (typeof baselines)[S];
