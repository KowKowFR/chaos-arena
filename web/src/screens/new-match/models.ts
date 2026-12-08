import type {
  Connection,
  ModelCatalogue,
  ModelInfo,
  ModelSpeed,
  Side,
} from "../../types/index.ts";

// What the screen reads from the model catalogue (`GET /api/models`,
// docs/read-api.md): the models, the connections that offer each of them,
// and the connections the referee can use now. The catalogue decides and the
// screen follows it: a model or a connection that the referee adds, removes
// or switches off shows up here without a release of the app.

/**
 * The rule-based opponent of each side, used to measure what the AI of that
 * side is worth: Red draws a random fault, Blue follows a fixed runbook.
 * Each is the `kind` of its player in the configuration.
 */
export const baselines = {
  red: "random",
  blue: "runbook",
} as const satisfies Record<Side, string>;

export type BaselineId<S extends Side = Side> = (typeof baselines)[S];

/** Filled bars of the speed indicator of a model row. */
export const speedBars = {
  slow: 1,
  medium: 2,
  fast: 3,
} as const satisfies Record<ModelSpeed, 1 | 2 | 3>;

/**
 * The connection of an AI player when the configuration names none
 * (`Connection::default()`).
 */
export const DEFAULT_CONNECTION: Connection = "api_credits";

/** The model of the catalogue with this id. */
export function findModel(
  catalogue: ModelCatalogue,
  id: string,
): ModelInfo | undefined {
  return catalogue.models.find((model) => model.id === id);
}

/** Whether `connection` offers `model`. */
export function isOffered(model: ModelInfo, connection: Connection): boolean {
  return model.connections.includes(connection);
}

/**
 * Whether the referee can use `connection` now: the catalogue lists it as
 * available (`ModelCatalogue::is_available`).
 */
export function isAvailable(
  catalogue: ModelCatalogue,
  connection: Connection,
): boolean {
  return catalogue.connections.some(
    (info) => info.connection === connection && info.available,
  );
}

/** The first connection the referee can use, in the order of the catalogue. */
export function firstAvailableConnection(
  catalogue: ModelCatalogue,
): Connection | undefined {
  return catalogue.connections.find((info) => info.available)?.connection;
}

/**
 * The model a side plays: the one picked for it when `connection` offers it,
 * otherwise the first model of the catalogue that `connection` offers. The
 * pick itself is kept, so the side gets it back with a connection that
 * offers it again.
 *
 * When `connection` offers no model at all, this is the pick, and the
 * configuration breaks a rule of the referee.
 */
export function playedModel(
  catalogue: ModelCatalogue,
  connection: Connection,
  pick: string,
): string {
  const offered = catalogue.models.filter((model) =>
    isOffered(model, connection),
  );
  if (offered.some((model) => model.id === pick)) {
    return pick;
  }
  return offered[0]?.id ?? pick;
}
