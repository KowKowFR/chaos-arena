import { defencesOn } from "../../rules/defences.ts";
import type {
  BluePlayer,
  ModelCatalogue,
  RedPlayer,
  Side,
  TournamentConfig,
} from "../../types/index.ts";
import type { MatchForm } from "./matchForm.ts";
import { playedModel } from "./models.ts";

// The configuration the screen submits to start a tournament: the body of
// `POST /api/tournaments`, the `TournamentConfig` generated from the Rust
// contract (docs/read-api.md).

/** A side played by a model, on the connection of the form. */
function aiPlayer(form: MatchForm, side: Side, catalogue: ModelCatalogue) {
  return {
    kind: "ai",
    model: playedModel(catalogue, form.connection, form.sides[side].model),
    connection: form.connection,
  } as const;
}

/**
 * Turns the form into the tournament configuration.
 *
 * - An AI player carries the model it plays (see `playedModel`) and the
 *   connection of the form.
 * - A baseline sends no model, even though the form remembers one: Red's is
 *   `{"kind":"random","seed":null}`, which asks the referee to draw the
 *   seed, and Blue's `{"kind":"runbook"}`.
 * - `alternate_roles` is sent as chosen; the problems of the screen say
 *   when it needs two AI players or an even number of rounds.
 * - The rules of play and Blue's budget are those of the form: a preset,
 *   or set one by one.
 * - The rules not on the screen are those of the default configuration.
 */
export function toTournamentConfig(
  form: MatchForm,
  catalogue: ModelCatalogue,
): TournamentConfig {
  const red: RedPlayer =
    form.sides.red.kind === "ai"
      ? aiPlayer(form, "red", catalogue)
      : { kind: "random", seed: null };
  const blue: BluePlayer =
    form.sides.blue.kind === "ai"
      ? aiPlayer(form, "blue", catalogue)
      : { kind: "runbook" };

  return {
    name: form.kept.name,
    series: form.kept.series,
    red,
    blue,
    rounds: form.rounds,
    max_round_duration_ms: form.kept.max_round_duration_ms,
    blue_budget: form.blueBudget,
    faults: [...form.faults],
    alternate_roles: form.alternateRoles,
    rules: form.rules,
    // Left out when none, as the referee reads a configuration without them.
    ...(defencesOn(form.defences).length > 0 && { defences: form.defences }),
  };
}
