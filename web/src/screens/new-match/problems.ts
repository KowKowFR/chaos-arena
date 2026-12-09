import { messages } from "../../i18n/index.ts";
import type {
  AiPlayer,
  Connection,
  ModelCatalogue,
  Side,
  TournamentConfig,
} from "../../types/index.ts";
import { findModel, isAvailable, isOffered } from "./models.ts";

// The rules the referee checks before it starts a tournament
// (docs/read-api.md, POST /api/tournaments), mirrored here so that the
// screen does not send a configuration it knows the referee refuses. The
// referee stays the authority: what it refuses all the same is shown as it
// says it.
//
// The reference is Rust: `TournamentConfig::problems`
// (crates/common/src/read_api/config.rs) and `ModelCatalogue::problems`
// (crates/common/src/read_api/models.rs).

/** `TournamentConfig::MIN_ROUNDS`. */
export const MIN_ROUNDS = 1;
/** `TournamentConfig::MAX_ROUNDS`. */
export const MAX_ROUNDS = 20;
/** `TournamentConfig::MAX_LABEL_CHARS`: of `name` and `series`. */
export const MAX_LABEL_CHARS = 64;

/** A rule a configuration breaks: one variant of `ConfigError` each. */
export type ConfigProblem =
  | { rule: "label"; field: "name" | "series" }
  | { rule: "blank_model"; side: Side }
  | { rule: "rounds"; rounds: number }
  | { rule: "round_duration" }
  | { rule: "tool_calls" }
  | { rule: "no_fault" }
  | { rule: "alternate_roles_need_models" }
  | { rule: "alternate_roles_odd_rounds"; rounds: number }
  | { rule: "unknown_model"; side: Side; model: string }
  | {
      rule: "model_not_on_connection";
      side: Side;
      model: string;
      connection: Connection;
    }
  | { rule: "connection_unavailable"; side: Side; connection: Connection };

const SIDES = ["red", "blue"] as const satisfies readonly Side[];

/** The model player of `side`, or `null` for a baseline. */
function aiPlayer(config: TournamentConfig, side: Side): AiPlayer | null {
  const player = config[side];
  return player.kind === "ai" ? player : null;
}

/**
 * Every rule of the configuration itself that is broken, in the order of
 * the fields; empty when it holds (`TournamentConfig::problems`):
 *
 * | Rule | Problem |
 * | --- | --- |
 * | `name` and `series`, when set, are not blank and hold at most 64 characters | `label` |
 * | the model of an AI player is not blank | `blank_model` |
 * | `rounds` is between 1 and 20 | `rounds` |
 * | `max_round_duration_ms` is not zero | `round_duration` |
 * | `blue_budget.tool_calls` is not zero | `tool_calls` |
 * | `faults` is not empty | `no_fault` |
 * | with `alternate_roles`, both players are AI | `alternate_roles_need_models` |
 * | with `alternate_roles`, `rounds` is even | `alternate_roles_odd_rounds` |
 *
 * `blue_budget.actions` may be zero: Blue then only observes and declares.
 */
export function configProblems(config: TournamentConfig): ConfigProblem[] {
  const problems: ConfigProblem[] = [];

  for (const field of ["name", "series"] as const) {
    const label = config[field];
    // Characters as Rust counts them: code points, not UTF-16 units.
    if (
      label !== null &&
      (label.trim() === "" || [...label].length > MAX_LABEL_CHARS)
    ) {
      problems.push({ rule: "label", field });
    }
  }
  for (const side of SIDES) {
    if (aiPlayer(config, side)?.model.trim() === "") {
      problems.push({ rule: "blank_model", side });
    }
  }
  if (
    !Number.isInteger(config.rounds) ||
    config.rounds < MIN_ROUNDS ||
    config.rounds > MAX_ROUNDS
  ) {
    problems.push({ rule: "rounds", rounds: config.rounds });
  }
  if (!(config.max_round_duration_ms > 0)) {
    problems.push({ rule: "round_duration" });
  }
  if (!(config.blue_budget.tool_calls >= 1)) {
    problems.push({ rule: "tool_calls" });
  }
  if (config.faults.length === 0) {
    problems.push({ rule: "no_fault" });
  }
  if (config.alternate_roles) {
    if (aiPlayer(config, "red") === null || aiPlayer(config, "blue") === null) {
      problems.push({ rule: "alternate_roles_need_models" });
    }
    if (config.rounds % 2 !== 0) {
      problems.push({
        rule: "alternate_roles_odd_rounds",
        rounds: config.rounds,
      });
    }
  }

  return problems;
}

/**
 * The AI players of `config` checked against the catalogue, Red first;
 * empty when both can play (`ModelCatalogue::problems`). For each AI
 * player, stopping at the first problem of the side: its model is in the
 * catalogue, its connection offers the model, and the referee can use the
 * connection. Baselines need nothing from the catalogue.
 */
export function catalogueProblems(
  catalogue: ModelCatalogue,
  config: TournamentConfig,
): ConfigProblem[] {
  const problems: ConfigProblem[] = [];

  for (const side of SIDES) {
    const player = aiPlayer(config, side);
    if (player === null) {
      continue;
    }
    const model = findModel(catalogue, player.model);
    if (model === undefined) {
      problems.push({ rule: "unknown_model", side, model: player.model });
    } else if (!isOffered(model, player.connection)) {
      problems.push({
        rule: "model_not_on_connection",
        side,
        model: player.model,
        connection: player.connection,
      });
    } else if (!isAvailable(catalogue, player.connection)) {
      problems.push({
        rule: "connection_unavailable",
        side,
        connection: player.connection,
      });
    }
  }

  return problems;
}

/**
 * Why the referee would refuse to start `config`, in the order it checks
 * (docs/read-api.md, Validation): the rules of the configuration, then, only
 * when they all hold, the players against the catalogue. Empty when the
 * referee should accept it. It can still refuse it for its own state: a
 * match already running.
 */
export function launchProblems(
  config: TournamentConfig,
  catalogue: ModelCatalogue,
): ConfigProblem[] {
  const own = configProblems(config);
  return own.length > 0 ? own : catalogueProblems(catalogue, config);
}

const t = messages.newMatch;

/**
 * What to do about `problem`, in words of the screen, which names the
 * connections as its cards do.
 */
export function describeProblem(problem: ConfigProblem): string {
  const side = (of: Side) => t.problems.sides[of];
  const connection = (of: Connection) => t.connection.modes[of].name;

  switch (problem.rule) {
    case "label":
      return t.problems.label[problem.field](MAX_LABEL_CHARS);
    case "blank_model":
      return t.problems.blankModel(side(problem.side));
    case "rounds":
      return t.problems.rounds(problem.rounds, MIN_ROUNDS, MAX_ROUNDS);
    case "round_duration":
      return t.problems.roundDuration;
    case "tool_calls":
      return t.problems.toolCalls;
    case "no_fault":
      return t.problems.noFault;
    case "alternate_roles_need_models":
      return t.problems.alternateRolesNeedModels;
    case "alternate_roles_odd_rounds":
      return t.problems.alternateRolesOddRounds(problem.rounds);
    case "unknown_model":
      return t.problems.unknownModel(side(problem.side), problem.model);
    // A side plays any model its connection offers (`playedModel`), so this
    // connection offers none.
    case "model_not_on_connection":
      return t.problems.noModel(connection(problem.connection));
    case "connection_unavailable":
      return t.problems.unavailable(connection(problem.connection));
  }
}

/**
 * The problems of `config` as the summary lists them: in the order of the
 * referee, each sentence once (both sides often break the same rule).
 */
export function problemTexts(
  config: TournamentConfig,
  catalogue: ModelCatalogue,
): string[] {
  return [...new Set(launchProblems(config, catalogue).map(describeProblem))];
}
