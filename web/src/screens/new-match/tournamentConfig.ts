import type { Side } from "../../types/index.ts";
import type { ConnectionMode, MatchForm } from "./matchForm.ts";
import { baselines, type BaselineId, type ModelId } from "./models.ts";

// The configuration the screen submits to start a tournament.
//
// The referee does not publish this type yet. Until it does, the shape is
// defined here and nowhere else: when the generated type lands, replace the
// types below with it and adapt `toTournamentConfig`; the form and the
// components do not change.

/** One side of the tournament: a model, or the baseline of that side. */
export type PlayerConfig<S extends Side = Side> =
  | { kind: "ai"; model: ModelId }
  | { kind: "baseline"; baseline: BaselineId<S> };

export interface TournamentConfig {
  red: PlayerConfig<"red">;
  blue: PlayerConfig<"blue">;
  connection: ConnectionMode;
  // Reserved for the rules (M5-07): rounds and allowed faults are added here
  // and filled in `toTournamentConfig`.
}

function toPlayerConfig<S extends Side>(
  form: MatchForm,
  side: S,
): PlayerConfig<S> {
  const { kind, model } = form.sides[side];
  return kind === "ai"
    ? { kind: "ai", model }
    : { kind: "baseline", baseline: baselines[side] };
}

/**
 * Turns the form into the tournament configuration. A side that plays its
 * baseline sends no model, even though the form remembers one.
 */
export function toTournamentConfig(form: MatchForm): TournamentConfig {
  return {
    red: toPlayerConfig(form, "red"),
    blue: toPlayerConfig(form, "blue"),
    connection: form.connection,
  };
}
