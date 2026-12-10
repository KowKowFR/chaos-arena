import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import {
  budgetOf,
  MAX_BUDGET,
  presets,
  rulesOf,
  rulesOfConfig,
  STANDARD_RULES,
} from "./presets.ts";

describe("rules presets", () => {
  it("are the referee's presets, as its samples serialize them", () => {
    const rules = samples.Rules as unknown as readonly unknown[];
    expect(rules).toContainEqual(rulesOf("max"));
    expect(rules).toContainEqual(rulesOf("standard"));
    expect(rules).toContainEqual(rulesOf("restricted"));
    expect(presets).toEqual(["max", "standard", "restricted", "custom"]);
  });

  it("give Blue the means to repair at full strength", () => {
    expect(rulesOf("max").referee_repairs).toBe(false);
    expect(budgetOf("max")).toEqual(MAX_BUDGET);
    expect(budgetOf("custom")).toBeNull();
    expect(rulesOf("custom")).toEqual({ ...STANDARD_RULES, preset: "custom" });
  });

  it("read the standard rules from a configuration that has none", () => {
    const config = { red: { kind: "random", seed: null } } as never;
    expect(rulesOfConfig(config)).toEqual(STANDARD_RULES);
  });
});
