/**
 * The models of the report: their names, the sides that used them, their
 * color, their share of the tokens and what they cost (the donut), and
 * Blue's efficiency with each (the bars).
 *
 * Names come from the model catalogue (`GET /api/models`); a model the
 * catalogue does not list, or any model while it is not loaded, is shown by
 * the identifier its usage records carry.
 *
 * Colors follow the sides (design/DESIGN.md §1: red and blue are reserved
 * for them): a model only Red called is red, one only Blue called is blue,
 * one both called is neutral. A second and a third model of the same side
 * get lighter shades of its color, so every slice of the donut is told
 * apart, and the legend names each one.
 */
import { messages } from "../../i18n/index.ts";
import type {
  ModelCatalogue,
  ModelEfficiency,
  ModelUsage,
  UsageBySide,
  UsageReport,
} from "../../types/index.ts";
import { formatUsd } from "../../ui/format.ts";

const t = messages.usage;

/** Display name of each model id the catalogue lists. */
export type ModelNames = ReadonlyMap<string, string>;

export function modelNames(catalogue: ModelCatalogue | undefined): ModelNames {
  return new Map(catalogue?.models.map((model) => [model.id, model.name]));
}

/** The sides that called a model. */
export type ModelRole = "red" | "blue" | "both";

/**
 * The sides that used a model: the ones with calls (docs/read-api.md,
 * `by_model`). `null` when neither has any.
 */
export function modelRole(usage: UsageBySide): ModelRole | null {
  const red = usage.red.calls > 0;
  const blue = usage.blue.calls > 0;
  if (red && blue) {
    return "both";
  }
  if (red) {
    return "red";
  }
  return blue ? "blue" : null;
}

const ROLE_COLORS: Record<ModelRole, string> = {
  red: "--re",
  blue: "--bl",
  both: "--mu",
};

/** The share of the side's color in each successive model of a side. */
const SHADES: readonly number[] = [100, 62, 38];

/** A color for `role`, the `rank`-th model of that role. */
function shade(role: ModelRole, rank: number): string {
  const percent = SHADES[rank % SHADES.length];
  const color = `var(${ROLE_COLORS[role]})`;
  return percent === 100
    ? color
    : `color-mix(in srgb, ${color} ${percent}%, var(--sf))`;
}

/**
 * The color of every model of the report, the same in the donut and in the
 * efficiency bars. A model Blue was configured with but that answered no
 * call in the period is one of Blue's.
 */
export function modelColors(
  byModel: readonly ModelUsage[],
  efficiency: readonly ModelEfficiency[],
): ReadonlyMap<string, string> {
  const colors = new Map<string, string>();
  const ranks: Record<ModelRole, number> = { red: 0, blue: 0, both: 0 };
  const assign = (model: string, role: ModelRole) => {
    if (!colors.has(model)) {
      colors.set(model, shade(role, ranks[role]));
      ranks[role] += 1;
    }
  };
  for (const entry of byModel) {
    assign(entry.model, modelRole(entry.usage) ?? "both");
  }
  for (const entry of efficiency) {
    assign(entry.model, "blue");
  }
  return colors;
}

/**
 * What the calls a model answered cost over the period, as the agents
 * estimated them, in millionths of a US dollar: the `cost_micro_usd` of
 * its `usage`, the sides and their sum.
 */
export type ModelCost = {
  red: number;
  blue: number;
  /** Both sides: `red` plus `blue`, as the report sends it. */
  total: number;
};

/** One slice of the donut. */
export type ModelSlice = {
  model: string;
  tokens: number;
  /** `tokens` over all the tokens of the period, from 0 to 1. */
  share: number;
  role: ModelRole | null;
  cost: ModelCost;
};

/**
 * The slices of the donut, largest first: the share of a model is its
 * `total_tokens` over the `total_tokens` of the period (docs/read-api.md).
 */
export function modelSlices(report: UsageReport): ModelSlice[] {
  const total = report.totals.total.total_tokens;
  return report.by_model.map((entry) => ({
    model: entry.model,
    tokens: entry.usage.total.total_tokens,
    share: total > 0 ? entry.usage.total.total_tokens / total : 0,
    role: modelRole(entry.usage),
    cost: {
      red: entry.usage.red.cost_micro_usd,
      blue: entry.usage.blue.cost_micro_usd,
      total: entry.usage.total.cost_micro_usd,
    },
  }));
}

/** The line under a model in the legend of the donut. */
export type ModelCostLine = {
  /**
   * The sides that called the model: "Blue" alone, or each side with what
   * it spent when both did ("Red $0.05 · Blue $0.22").
   */
  sides: string;
  /** What the model cost, both sides together: "$0.27". */
  total: string;
  /** The whole line as a screen reader says it. */
  spoken: string;
};

/**
 * Who called a model and what it cost: the line under its name in the
 * legend of the donut. `null` for a model no side called.
 *
 * Each amount is the exact sum the report serves, rounded to the cent on
 * its own as every amount of the screen (`formatUsd`): the sides of a
 * model both used may add up to a cent more or less than its total.
 */
export function modelCostLine(slice: ModelSlice): ModelCostLine | null {
  const { role, cost } = slice;
  if (role === null) {
    return null;
  }
  const total = formatUsd(cost.total);
  if (role === "both") {
    const red = formatUsd(cost.red);
    const blue = formatUsd(cost.blue);
    return {
      sides: t.models.sideCosts(red, blue),
      total,
      spoken: t.models.spokenCosts(total, red, blue),
    };
  }
  return {
    sides: t.sides[role],
    total,
    spoken: t.models.spokenCost(t.sides[role], total),
  };
}

/**
 * The value that fills a bar of the efficiency card: the next round number
 * above the largest value (1, 2, 2.5 or 5 times a power of ten), so no bar
 * is full and the bars compare against a figure a reader can place.
 */
export function niceCeiling(value: number): number {
  if (value <= 0) {
    return 1;
  }
  const magnitude = 10 ** Math.floor(Math.log10(value));
  for (const step of [1, 2, 2.5, 5]) {
    if (value <= step * magnitude) {
      return step * magnitude;
    }
  }
  return 10 * magnitude;
}

/**
 * The line under a bar of the efficiency card: how many of the counted
 * rounds Blue resolved with the model ("resolves 82 % of the rounds" of the
 * mockup is `resolved / rounds`). No rate without a counted round.
 */
export function efficiencyNote(entry: ModelEfficiency): string {
  if (entry.rounds === 0) {
    return t.efficiency.noRound;
  }
  if (entry.resolved === 0) {
    return t.efficiency.noResolved(entry.rounds);
  }
  return t.efficiency.resolves(
    Math.round((entry.resolved / entry.rounds) * 100),
    entry.rounds,
  );
}
