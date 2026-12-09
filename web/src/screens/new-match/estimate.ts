import type {
  ModelCatalogue,
  Side,
  TournamentConfig,
} from "../../types/index.ts";
import { findModel } from "./models.ts";

/**
 * What a tournament is expected to take, for the summary bar. The fields of
 * `TournamentEstimate` in Rust (crates/common/src/read_api/models.rs).
 */
export interface TournamentEstimate {
  /**
   * Expected duration of the whole tournament, in milliseconds; `null` when
   * the catalogue has no duration to estimate it from.
   */
  duration_ms: number | null;
  /**
   * Expected consumption of API credits, in millionths of a US dollar.
   * `0` when no side plays on the API credits: no credits consumed. `null`
   * when a side does and the catalogue has no cost for its model.
   */
  credits_micro_usd: number | null;
}

/**
 * The estimate of `config`, exactly as the contract defines it
 * (`ModelCatalogue::estimate`, docs/read-api.md, Derived numbers):
 *
 * - duration = `rounds` × `round_duration_estimate_ms`;
 * - credits = the sum over the rounds of (Red's share + Blue's share), with
 *   the players of each round: when the tournament alternates roles with two
 *   models, the even rounds are priced with the models the other way round.
 *   The share of a side is the `round_cost_as_<side>_micro_usd` of its model
 *   when the side is an AI player on `api_credits`, and 0 otherwise (a
 *   baseline, a Claude Code session, Ollama).
 *
 * The per-round numbers are the referee's: the screen only multiplies.
 */
export function estimate(
  catalogue: ModelCatalogue,
  config: TournamentConfig,
): TournamentEstimate {
  const share = (player: AnyPlayer, side: Side): number | null => {
    if (player.kind !== "ai" || player.connection !== "api_credits") {
      return 0;
    }
    const model = findModel(catalogue, player.model);
    const cost =
      side === "red"
        ? model?.round_cost_as_red_micro_usd
        : model?.round_cost_as_blue_micro_usd;
    return cost ?? null;
  };
  const roundCost = (red: AnyPlayer, blue: AnyPlayer): number | null => {
    const redShare = share(red, "red");
    const blueShare = share(blue, "blue");
    return redShare === null || blueShare === null
      ? null
      : redShare + blueShare;
  };

  const swaps =
    config.alternate_roles &&
    config.red.kind === "ai" &&
    config.blue.kind === "ai";
  const odd = roundCost(config.red, config.blue);
  const even = swaps ? roundCost(config.blue, config.red) : odd;
  const evenRounds = Math.floor(config.rounds / 2);
  const oddRounds = config.rounds - evenRounds;
  const round = catalogue.round_duration_estimate_ms;

  return {
    duration_ms: round === null ? null : config.rounds * round,
    credits_micro_usd:
      odd === null || even === null
        ? null
        : oddRounds * odd + evenRounds * even,
  };
}

type AnyPlayer = TournamentConfig["red"] | TournamentConfig["blue"];
