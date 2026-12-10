import type {
  BluePlayer,
  RedPlayer,
  RoundPlayers,
  Side,
  TournamentConfig,
} from "../types/index.ts";

// Who plays each side of a round, mirrored from the Rust contract:
// `TournamentConfig::players_in_round` (crates/common/src/read_api/config.rs).

/**
 * Whether the two models play the other way round in round `number`: an
 * even round of a tournament that alternates roles.
 */
export function swapsInRound(
  config: TournamentConfig,
  number: number,
): boolean {
  return config.alternate_roles && number % 2 === 0;
}

/**
 * Who plays each side in round `number` (from 1): the players of the
 * configuration, or, in an even round of a tournament that alternates roles,
 * the model of `blue` attacking and the model of `red` defending.
 */
export function playersInRound(
  config: TournamentConfig,
  number: number,
): RoundPlayers {
  const { red, blue } = config;
  if (swapsInRound(config, number) && red.kind === "ai" && blue.kind === "ai") {
    return { red: blue, blue: red };
  }
  return { red, blue };
}

/**
 * The model of a player, or `null` for a baseline (the random Red, the
 * runbook Blue).
 */
export function modelOf(player: RedPlayer | BluePlayer): string | null {
  return player.kind === "ai" ? player.model : null;
}

/** The model that plays `side` in round `number`, or `null` for a baseline. */
export function modelInRound(
  config: TournamentConfig,
  number: number,
  side: Side,
): string | null {
  return modelOf(playersInRound(config, number)[side]);
}

/** A player of the tournament, whatever side it plays: `A` is the player
 * the configuration puts on `red`, `B` the one on `blue`. */
export type Slot = "A" | "B";

/**
 * Which player plays `side` in round `number`: in a tournament that
 * alternates roles, A defends and B attacks in the even rounds. With the
 * same model on both sides, the slot is how to tell them apart.
 */
export function slotInRound(
  config: TournamentConfig,
  number: number,
  side: Side,
): Slot {
  const swapped = swapsInRound(config, number);
  return (side === "red") !== swapped ? "A" : "B";
}
