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
  modelNames,
  modelRole,
  modelSlices,
  niceCeiling,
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
      "Resolves 83% of 6 rounds",
    );
    expect(efficiencyNote(efficiency("opus", 1, 1))).toBe(
      "Resolves 100% of 1 round",
    );
    expect(efficiencyNote(efficiency("opus", 2, 0))).toBe(
      "No round resolved out of 2",
    );
    expect(efficiencyNote(efficiency("opus", 0, 0))).toBe(
      "No finished round counted yet",
    );
  });
});
