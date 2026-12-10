import type {
  BlueBudget,
  Rules,
  RulesPreset,
  TournamentConfig,
} from "../types/index.ts";

// The rules of play of a tournament (`TournamentConfig.rules`): the presets
// of the New match screen, the budget each preset gives Blue, and what the
// rules mean in a line for people. The referee enforces the rules; these are
// the same values, written once for the screen.

/** The presets offered, strongest first. */
export const presets: readonly RulesPreset[] = [
  "max",
  "standard",
  "restricted",
  "custom",
];

/** The standard rules: those of a configuration that names none. */
export const STANDARD_RULES: Rules = {
  preset: "standard",
  max_faults: 2,
  intensity: "full",
  referee_repairs: true,
  relaxed_pairs: false,
};

/** The standard budget of Blue. */
export const STANDARD_BUDGET: BlueBudget = { tool_calls: 30, actions: 4 };

/** Blue's budget at full strength: enough actions to repair two faults. */
export const MAX_BUDGET: BlueBudget = { tool_calls: 50, actions: 8 };

/**
 * The rules of a preset, as `Rules::of` gives them in the referee. `custom`
 * starts from the standard rules.
 */
export function rulesOf(preset: RulesPreset): Rules {
  switch (preset) {
    case "max":
      return {
        preset,
        max_faults: 2,
        intensity: "full",
        referee_repairs: false,
        relaxed_pairs: true,
      };
    case "restricted":
      return {
        preset,
        max_faults: 1,
        intensity: "gentle",
        referee_repairs: true,
        relaxed_pairs: false,
      };
    case "standard":
    case "custom":
      return { ...STANDARD_RULES, preset };
  }
}

/** The budget of Blue that goes with a preset; `null` keeps the one set. */
export function budgetOf(preset: RulesPreset): BlueBudget | null {
  switch (preset) {
    case "max":
      return MAX_BUDGET;
    case "standard":
    case "restricted":
      return STANDARD_BUDGET;
    case "custom":
      return null;
  }
}

/**
 * The rules of a stored configuration. A configuration written before the
 * rules existed has none: it was played by the standard rules.
 */
export function rulesOfConfig(config: TournamentConfig): Rules {
  return (config as Partial<TournamentConfig>).rules ?? STANDARD_RULES;
}
