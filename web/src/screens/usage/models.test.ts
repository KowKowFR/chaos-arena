import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type {
  ModelCatalogue,
  ModelEfficiency,
  ModelUsage,
  UsageBySide,
  UsageReport,
  UsageTotals,
} from "../../types/index.ts";
import {
  efficiencyNote,
  modelColors,
  modelCostLine,
  modelNames,
  modelRole,
  modelSlices,
  niceCeiling,
  type ModelRole,
  type ModelSlice,
} from "./models.ts";

const [, tournamentReport] = samples.UsageReport as UsageReport[];

function totals(calls: number, tokens: number): UsageTotals {
  return {
    calls,
    input_tokens: tokens,
    output_tokens: 0,
    cache_creation_input_tokens: 0,
    cache_read_input_tokens: 0,
    total_tokens: tokens,
    duration_ms: 0,
    cost_micro_usd: 0,
  };
}

function sides(red: number, blue: number): UsageBySide {
  return {
    red: totals(red > 0 ? 1 : 0, red),
    blue: totals(blue > 0 ? 1 : 0, blue),
    total: totals((red > 0 ? 1 : 0) + (blue > 0 ? 1 : 0), red + blue),
  };
}

function model(id: string, red: number, blue: number): ModelUsage {
  return { model: id, usage: sides(red, blue) };
}

function efficiency(
  id: string,
  rounds: number,
  resolved: number,
): ModelEfficiency {
  return {
    model: id,
    rounds,
    resolved,
    tokens: 1000,
    tokens_per_resolved_round: resolved === 0 ? null : 1000 / resolved,
  };
}

describe("modelNames", () => {
  it("names the models the catalogue lists, and nothing else", () => {
    const names = modelNames(samples.ModelCatalogue[0] as ModelCatalogue);

    expect(names.get("claude-opus-5-5")).toBe("Claude Opus 5.5");
    expect(names.get("llama3.3")).toBe("Local model (Ollama)");
    expect(names.get("mistral")).toBeUndefined();
    expect(modelNames(undefined).size).toBe(0);
  });
});

describe("modelRole", () => {
  it("is the sides with calls", () => {
    expect(modelRole(sides(10, 0))).toBe("red");
    expect(modelRole(sides(0, 10))).toBe("blue");
    expect(modelRole(sides(10, 10))).toBe("both");
    expect(modelRole(sides(0, 0))).toBeNull();
  });
});

describe("modelColors", () => {
  it("gives each side's models its color, lighter for the second and third", () => {
    const colors = modelColors(
      [
        model("opus", 0, 600),
        model("sonnet", 300, 0),
        model("haiku", 0, 100),
        model("shared", 50, 50),
      ],
      [efficiency("opus", 1, 1), efficiency("fable", 1, 0)],
    );

    expect(colors.get("opus")).toBe("var(--bl)");
    expect(colors.get("sonnet")).toBe("var(--re)");
    expect(colors.get("haiku")).toBe(
      "color-mix(in srgb, var(--bl) 62%, var(--sf))",
    );
    expect(colors.get("shared")).toBe("var(--mu)");
    // Blue played it without a call in the period: one of Blue's.
    expect(colors.get("fable")).toBe(
      "color-mix(in srgb, var(--bl) 38%, var(--sf))",
    );
  });
});

describe("modelSlices", () => {
  it("shares the tokens of the period between the models, largest first", () => {
    const slices = modelSlices(tournamentReport);

    expect(slices.map((slice) => slice.model)).toEqual([
      "claude-opus-5-5",
      "claude-sonnet-5-5",
    ]);
    expect(slices[0].share).toBeCloseTo(46_620 / 56_550);
    expect(slices[1].share).toBeCloseTo(9930 / 56_550);
    expect(slices.map((slice) => slice.role)).toEqual(["blue", "red"]);
  });

  it("has no share of an empty period", () => {
    const report: UsageReport = {
      ...tournamentReport,
      totals: sides(0, 0),
      by_model: [model("opus", 0, 0)],
    };

    expect(modelSlices(report)[0].share).toBe(0);
  });

  it("carries what each model cost, side by side and in all", () => {
    const slices = modelSlices(tournamentReport);

    expect(slices.map((slice) => slice.cost)).toEqual([
      { red: 0, blue: 223_900, total: 223_900 },
      { red: 50_250, blue: 0, total: 50_250 },
    ]);
  });
});

describe("modelCostLine", () => {
  /** A model of `role` whose calls cost `red` and `blue` micro-dollars. */
  function priced(
    role: ModelRole | null,
    red: number,
    blue: number,
  ): ModelSlice {
    return {
      model: "claude-opus-5-5",
      tokens: 1000,
      share: 1,
      role,
      cost: { red, blue, total: red + blue },
    };
  }

  it("names the one side that called a model, and what the model cost", () => {
    const [opus, sonnet] = modelSlices(tournamentReport);

    expect(modelCostLine(opus)).toEqual({
      sides: "Blue",
      total: "0,22\u00a0$",
      spoken: "Blue, coût estimé 0,22\u00a0$.",
    });
    expect(modelCostLine(sonnet)).toEqual({
      sides: "Red",
      total: "0,05\u00a0$",
      spoken: "Red, coût estimé 0,05\u00a0$.",
    });
  });

  it("splits the cost of a model both sides called", () => {
    expect(modelCostLine(priced("both", 50_250, 223_900))).toEqual({
      sides: "Red 0,05\u00a0$ · Blue 0,22\u00a0$",
      total: "0,27\u00a0$",
      spoken:
        "Red et Blue, coût estimé 0,27\u00a0$ : Red 0,05\u00a0$, Blue 0,22\u00a0$.",
    });
  });

  it("rounds each amount to the cent on its own, half a cent up", () => {
    const halves = modelCostLine(priced("both", 15_000, 15_000));
    // $0.015 each is $0.02, and $0.03 in all: the parts are not summed.
    expect(halves?.sides).toBe("Red 0,02\u00a0$ · Blue 0,02\u00a0$");
    expect(halves?.total).toBe("0,03\u00a0$");

    expect(modelCostLine(priced("blue", 0, 1_234_567))?.total).toBe(
      "1,23\u00a0$",
    );
    expect(modelCostLine(priced("blue", 0, 1_235_000))?.total).toBe(
      "1,24\u00a0$",
    );
  });

  it("never writes a cost that is not zero as $0.00", () => {
    const slivers = modelCostLine(priced("both", 4000, 4000));

    expect(slivers?.sides).toBe("Red <0,01\u00a0$ · Blue <0,01\u00a0$");
    expect(slivers?.total).toBe("0,01\u00a0$");
    expect(modelCostLine(priced("red", 1, 0))?.total).toBe("<0,01\u00a0$");
  });

  it("writes $0.00 for a model whose calls cost nothing, a local one", () => {
    expect(modelCostLine(priced("red", 0, 0))).toEqual({
      sides: "Red",
      total: "0,00\u00a0$",
      spoken: "Red, coût estimé 0,00\u00a0$.",
    });
  });

  it("has no line for a model no side called", () => {
    expect(modelCostLine(priced(null, 0, 0))).toBeNull();
  });
});

describe("niceCeiling", () => {
  it("rounds the largest bar up to 1, 2, 2.5 or 5 times a power of ten", () => {
    expect(niceCeiling(91_200)).toBe(100_000);
    expect(niceCeiling(37_710)).toBe(50_000);
    expect(niceCeiling(20_000)).toBe(20_000);
    expect(niceCeiling(2100)).toBe(2500);
    expect(niceCeiling(0)).toBe(1);
  });
});

describe("efficiencyNote", () => {
  it("says the share of the counted rounds resolved, and nothing without one", () => {
    expect(efficiencyNote(efficiency("opus", 6, 5))).toBe(
      "Résout 83\u00a0% de 6 manches",
    );
    expect(efficiencyNote(efficiency("opus", 1, 1))).toBe(
      "Résout 100\u00a0% de 1 manche",
    );
    expect(efficiencyNote(efficiency("opus", 2, 0))).toBe(
      "Aucune manche résolue sur 2",
    );
    expect(efficiencyNote(efficiency("opus", 0, 0))).toBe(
      "Aucune manche terminée comptée pour l'instant",
    );
  });
});
