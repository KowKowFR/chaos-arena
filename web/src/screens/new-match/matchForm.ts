import {
  ALL_DEFENCES,
  NO_DEFENCES,
  type DefenceKey,
} from "../../rules/defences.ts";
import { budgetOf, rulesOf, rulesOfConfig } from "../../rules/presets.ts";
import type {
  BlueBudget,
  Defences,
  Connection,
  FaultKind,
  ModelCatalogue,
  Rules,
  RulesPreset,
  Side,
  TournamentConfig,
} from "../../types/index.ts";
import { DEFAULT_CONNECTION, firstAvailableConnection } from "./models.ts";

/** Who plays a side: a model, or the rule-based baseline of that side. */
export type PlayerKind = "ai" | "baseline";

export const playerKinds = [
  "ai",
  "baseline",
] as const satisfies readonly PlayerKind[];

/**
 * The numbers of rounds the screen offers (design/DESIGN.md §6.3). The
 * referee accepts 1 to 20.
 */
export const roundChoices = [5, 10, 20] as const;

/**
 * The kinds of fault, in the order of the catalogue (`FaultKind`): the order
 * of the toggles, and of `faults` in the configuration.
 */
export const faultKinds = [
  "pod_kill",
  "network_latency",
  "packet_loss",
  "http_error",
  "cpu_stress",
  "memory_stress",
  "bad_config",
  "scale_to_zero",
] as const satisfies readonly FaultKind[];

/** The choices made for one side. */
export interface SideForm {
  kind: PlayerKind;
  /**
   * Model picked for the AI: an id of the catalogue, or `""` while none is.
   * Kept while the side plays its baseline, and while the connection does
   * not offer it, so the side gets it back (`playedModel` in models.ts).
   */
  model: string;
}

/**
 * Everything the user chooses on the New match screen. This is the single
 * state of the form: sections read it and change it through the pure
 * functions below, and `toTournamentConfig` turns it into what is submitted.
 */
export interface MatchForm {
  sides: Record<Side, SideForm>;
  /**
   * How the AI players reach their model. The screen has one choice, sent
   * for both players (docs/read-api.md, open point 31).
   */
  connection: Connection;
  /** Number of rounds. */
  rounds: number;
  /** The kinds of fault Red may inject, each once, in catalogue order. */
  faults: readonly FaultKind[];
  /**
   * The two models swap sides every round (`alternate_roles`): Red's model
   * attacks in the odd rounds, Blue's in the even ones. Both sides must be
   * AI and the number of rounds even.
   */
  alternateRoles: boolean;
  /** The rules of play: a preset, or rules set one by one (`custom`). */
  rules: Rules;
  /** What Blue may spend in a round; the presets set it. */
  blueBudget: BlueBudget;
  /** The preventive defences set up before each round. */
  defences: Defences;
  /**
   * The rest of the default configuration, sent as it came. The screen shows
   * the maximum round duration; it does not change it.
   */
  kept: Pick<TournamentConfig, "name" | "series" | "max_round_duration_ms">;
}

/** `kinds` in catalogue order, each once, without kinds this build does not know. */
function inCatalogueOrder(kinds: readonly FaultKind[]): FaultKind[] {
  return faultKinds.filter((kind) => kinds.includes(kind));
}

/**
 * The form as the screen opens: the default configuration of the catalogue,
 * the one place the defaults of the design come from (docs/read-api.md).
 *
 * A side that the default gives to its baseline has no model picked yet; it
 * plays the first model its connection offers once switched to AI. Without
 * any AI player, the connection is the first one the referee can use.
 */
export function matchFormFrom(catalogue: ModelCatalogue): MatchForm {
  const config = catalogue.default_config;
  const red = config.red.kind === "ai" ? config.red : null;
  const blue = config.blue.kind === "ai" ? config.blue : null;

  return {
    sides: {
      red: { kind: red ? "ai" : "baseline", model: red?.model ?? "" },
      blue: { kind: blue ? "ai" : "baseline", model: blue?.model ?? "" },
    },
    connection:
      red?.connection ??
      blue?.connection ??
      firstAvailableConnection(catalogue) ??
      DEFAULT_CONNECTION,
    rounds: config.rounds,
    faults: inCatalogueOrder(config.faults),
    alternateRoles: config.alternate_roles,
    rules: rulesOfConfig(config),
    blueBudget: config.blue_budget,
    defences: config.defences ?? NO_DEFENCES,
    kept: {
      name: config.name,
      series: config.series,
      max_round_duration_ms: config.max_round_duration_ms,
    },
  };
}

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
  model: string,
): MatchForm {
  return {
    ...form,
    sides: { ...form.sides, [side]: { ...form.sides[side], model } },
  };
}

/** Picks the connection. The models picked are kept. */
export function withConnection(
  form: MatchForm,
  connection: Connection,
): MatchForm {
  return { ...form, connection };
}

/** Turns the swap of roles between rounds on or off. */
export function withAlternateRoles(
  form: MatchForm,
  alternateRoles: boolean,
): MatchForm {
  return { ...form, alternateRoles };
}

/** Sets the number of rounds. */
export function withRounds(form: MatchForm, rounds: number): MatchForm {
  return { ...form, rounds };
}

/**
 * Allows or forbids one kind of fault. The last kind allowed stays allowed:
 * the referee refuses a configuration without any (docs/read-api.md).
 */
export function withFault(
  form: MatchForm,
  kind: FaultKind,
  allowed: boolean,
): MatchForm {
  const faults = allowed
    ? inCatalogueOrder([...form.faults, kind])
    : form.faults.filter((other) => other !== kind);
  return faults.length === 0 ? form : { ...form, faults };
}

/** Allows every kind of fault (« Tout cocher »). */
export function withAllFaults(form: MatchForm): MatchForm {
  return { ...form, faults: [...faultKinds] };
}

/**
 * Picks a preset: its rules, and the budget of Blue that goes with it. `max`
 * also allows every kind of fault. `custom` keeps the rules and the budget
 * set, to be changed one by one.
 */
export function withPreset(form: MatchForm, preset: RulesPreset): MatchForm {
  if (preset === "custom") {
    return { ...form, rules: { ...form.rules, preset } };
  }
  const budget = budgetOf(preset);
  return {
    ...form,
    rules: rulesOf(preset),
    blueBudget: budget ?? form.blueBudget,
    faults: preset === "max" ? [...faultKinds] : form.faults,
  };
}

/** Changes one rule: the rules become `custom`. */
export function withRule(
  form: MatchForm,
  change: Partial<Omit<Rules, "preset">>,
): MatchForm {
  return { ...form, rules: { ...form.rules, ...change, preset: "custom" } };
}

/** Changes Blue's budget: the rules become `custom`. */
export function withBlueBudget(
  form: MatchForm,
  change: Partial<BlueBudget>,
): MatchForm {
  return {
    ...form,
    blueBudget: { ...form.blueBudget, ...change },
    rules: { ...form.rules, preset: "custom" },
  };
}

/** Switches one preventive defence on or off. */
export function withDefence(
  form: MatchForm,
  key: DefenceKey,
  on: boolean,
): MatchForm {
  return { ...form, defences: { ...form.defences, [key]: on } };
}

/** Switches every preventive defence on. */
export function withAllDefences(form: MatchForm): MatchForm {
  return { ...form, defences: ALL_DEFENCES };
}
