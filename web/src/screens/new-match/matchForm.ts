import type { Side } from "../../types/index.ts";
import type { ModelId } from "./models.ts";

/** Who plays a side: a model, or the rule-based baseline of that side. */
export type PlayerKind = "ai" | "baseline";

export const playerKinds = [
  "ai",
  "baseline",
] as const satisfies readonly PlayerKind[];

/** How the agents reach Claude. */
export type ConnectionMode =
  "api_credits" | "claude_code_session" | "local_ollama";

/** The connection modes, in display order. */
export const connectionModes = [
  "api_credits",
  "claude_code_session",
  "local_ollama",
] as const satisfies readonly ConnectionMode[];

/** The choices made for one side. */
export interface SideForm {
  kind: PlayerKind;
  /**
   * Model picked for the AI. Kept while the side plays its baseline, so
   * switching back to AI restores the choice.
   */
  model: ModelId;
}

/**
 * Everything the user chooses on the New match screen. This is the single
 * state of the form: sections read it and change it through the pure
 * functions below, and `toTournamentConfig` turns it into what is submitted.
 */
export interface MatchForm {
  sides: Record<Side, SideForm>;
  connection: ConnectionMode;
  // Reserved for the rules section (M5-07): the number of rounds and the
  // faults Red may use are added here as new fields, with their defaults in
  // `defaultMatchForm` and their own update functions.
}

/** The form as the screen opens (design/DESIGN.md §6.3). */
export const defaultMatchForm: MatchForm = {
  sides: {
    red: { kind: "ai", model: "claude-sonnet-5-5" },
    blue: { kind: "ai", model: "claude-opus-5-5" },
  },
  connection: "api_credits",
};

/** Switches a side between AI and baseline. Its model choice is kept. */
export function withSideKind(
  form: MatchForm,
  side: Side,
  kind: PlayerKind,
): MatchForm {
  return {
    ...form,
    sides: { ...form.sides, [side]: { ...form.sides[side], kind } },
  };
}

/** Picks the model of a side. */
export function withSideModel(
  form: MatchForm,
  side: Side,
  model: ModelId,
): MatchForm {
  return {
    ...form,
    sides: { ...form.sides, [side]: { ...form.sides[side], model } },
  };
}

/** Picks the connection mode. */
export function withConnection(
  form: MatchForm,
  connection: ConnectionMode,
): MatchForm {
  return { ...form, connection };
}
