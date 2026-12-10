import { describe, expect, expectTypeOf, it } from "vitest";
import { messages } from "../../i18n/index.ts";
import { samples } from "../../types/generated/samples.ts";
import type { FaultKind } from "../../types/index.ts";
import {
  faultKinds,
  matchFormFrom,
  playerKinds,
  roundChoices,
  withAllFaults,
  withAlternateRoles,
  withBlueBudget,
  withConnection,
  withFault,
  withPreset,
  withRounds,
  withRule,
  withSideKind,
  withSideModel,
} from "./matchForm.ts";
import { rulesOf } from "../../rules/presets.ts";
import { baselines } from "./models.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

const catalogue = sampleCatalogue();
const form = matchFormFrom(catalogue);

describe("copy of the players", () => {
  it("has a badge and a description for every model of the catalogue", () => {
    for (const model of catalogue.models) {
      expect(Object.hasOwn(messages.newMatch.models, model.id), model.id).toBe(
        true,
      );
    }
    for (const copy of Object.values(messages.newMatch.models)) {
      expect(copy.badge).toBeTruthy();
      expect(copy.description).toBeTruthy();
    }
  });

  it("has a name and a description for every baseline", () => {
    for (const baseline of Object.values(baselines)) {
      expect(messages.newMatch.baselines[baseline].name).toBeTruthy();
      expect(messages.newMatch.baselines[baseline].description).toBeTruthy();
    }
  });

  it("gives Red the random baseline and Blue the runbook", () => {
    expect(baselines).toEqual({ red: "random", blue: "runbook" });
  });

  it("lists AI before Baseline", () => {
    expect(playerKinds).toEqual(["ai", "baseline"]);
  });
});

describe("faultKinds", () => {
  it("lists the eight kinds of fault in the order of the catalogue", () => {
    expect(faultKinds).toEqual(samples.FaultKind);
    expectTypeOf<(typeof faultKinds)[number]>().toEqualTypeOf<FaultKind>();
  });
});

describe("matchFormFrom", () => {
  it("opens on the default players of the catalogue: Red = Sonnet 5.5, Blue = Opus 5.5", () => {
    expect(form.sides).toEqual({
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    });
    expect(form.connection).toBe("api_credits");
  });

  it("takes the rules from the default configuration", () => {
    expect(form.rounds).toBe(20);
    expect(form.faults).toEqual(faultKinds);
    expect(form.kept).toEqual({
      name: null,
      series: null,
      max_round_duration_ms: 600_000,
    });
    expect(form.blueBudget).toEqual({ tool_calls: 30, actions: 4 });
    expect(form.rules.preset).toBe("standard");
  });

  it("follows another default configuration", () => {
    const other = matchFormFrom(
      catalogueWith({
        defaults: {
          name: "Dry run",
          red: {
            kind: "ai",
            model: "claude-haiku-5-5",
            connection: "claude_code_session",
          },
          rounds: 3,
          max_round_duration_ms: 300_000,
          blue_budget: { tool_calls: 10, actions: 0 },
          faults: ["packet_loss", "pod_kill"],
        },
      }),
    );

    expect(other.sides.red).toEqual({ kind: "ai", model: "claude-haiku-5-5" });
    expect(other.connection).toBe("claude_code_session");
    expect(other.rounds).toBe(3);
    expect(other.faults).toEqual(["pod_kill", "packet_loss"]);
    expect(other.kept).toEqual({
      name: "Dry run",
      series: null,
      max_round_duration_ms: 300_000,
    });
    expect(other.blueBudget).toEqual({ tool_calls: 10, actions: 0 });
  });

  it("opens a side on its baseline when the default does, with no model picked", () => {
    const baselines = matchFormFrom(
      catalogueWith({
        defaults: {
          red: { kind: "random", seed: null },
          blue: { kind: "runbook" },
        },
      }),
    );

    expect(baselines.sides).toEqual({
      red: { kind: "baseline", model: "" },
      blue: { kind: "baseline", model: "" },
    });
  });

  it("picks the first available connection when no default player is an AI", () => {
    const defaults = {
      red: { kind: "random", seed: 42 },
      blue: { kind: "runbook" },
    } as const;

    expect(
      matchFormFrom(
        catalogueWith({ defaults, available: { api_credits: false } }),
      ).connection,
    ).toBe("claude_code_session");
    expect(
      matchFormFrom(
        catalogueWith({
          defaults,
          available: { api_credits: false, claude_code_session: false },
        }),
      ).connection,
    ).toBe("api_credits");
  });

  it("keeps each kind of fault once, in catalogue order, and only kinds it knows", () => {
    const faults = [
      "scale_to_zero",
      "pod_kill",
      "scale_to_zero",
      "disk_full",
    ] as unknown as FaultKind[];

    expect(
      matchFormFrom(catalogueWith({ defaults: { faults } })).faults,
    ).toEqual(["pod_kill", "scale_to_zero"]);
  });
});

describe("withSideKind", () => {
  it("switches one side and keeps its model for the way back", () => {
    const baseline = withSideKind(form, "red", "baseline");

    expect(baseline.sides.red).toEqual({
      kind: "baseline",
      model: "claude-sonnet-5-5",
    });
    expect(withSideKind(baseline, "red", "ai")).toEqual(form);
  });

  it("leaves the other side, the rest of the form and the original form untouched", () => {
    const before = structuredClone(form);

    const next = withSideKind(form, "blue", "baseline");

    expect(next.sides.red).toBe(form.sides.red);
    expect(next.connection).toBe(form.connection);
    expect(next.faults).toBe(form.faults);
    expect(next.kept).toBe(form.kept);
    expect(form).toEqual(before);
  });
});

describe("withSideModel", () => {
  it("picks the model of one side only", () => {
    const next = withSideModel(form, "blue", "claude-fable-5-2");

    expect(next.sides.blue).toEqual({ kind: "ai", model: "claude-fable-5-2" });
    expect(next.sides.red).toBe(form.sides.red);
  });

  it("lets both sides play the same model", () => {
    const next = withSideModel(form, "red", "claude-opus-5-5");

    expect(next.sides.red.model).toBe(next.sides.blue.model);
  });
});

describe("withConnection", () => {
  it("picks the connection and keeps the models picked", () => {
    const next = withConnection(form, "local_ollama");

    expect(next.connection).toBe("local_ollama");
    expect(next.sides).toBe(form.sides);
  });
});

describe("withRounds", () => {
  it("offers 5, 10 and 20 rounds, all within the bounds of the referee (1 to 20)", () => {
    expect(roundChoices).toEqual([5, 10, 20]);
    for (const rounds of roundChoices) {
      expect(rounds).toBeGreaterThanOrEqual(1);
      expect(rounds).toBeLessThanOrEqual(20);
    }
  });

  it("turns the swap of roles on and off and changes nothing else", () => {
    const swapped = withAlternateRoles(form, true);

    expect(form.alternateRoles).toBe(false);
    expect(swapped).toEqual({ ...form, alternateRoles: true });
    expect(withAlternateRoles(swapped, false)).toEqual(form);
  });

  it("sets the number of rounds and nothing else", () => {
    const next = withRounds(form, 5);

    expect(next.rounds).toBe(5);
    expect({ ...next, rounds: form.rounds }).toEqual(form);
  });
});

describe("withFault", () => {
  it("forbids a kind of fault and allows it again, in catalogue order", () => {
    const without = withFault(form, "packet_loss", false);

    expect(without.faults).toEqual([
      "pod_kill",
      "network_latency",
      "http_error",
      "cpu_stress",
      "memory_stress",
      "bad_config",
      "scale_to_zero",
    ]);
    expect(withFault(without, "packet_loss", true).faults).toEqual(faultKinds);
  });

  it("lists a kind allowed twice once", () => {
    expect(withFault(form, "pod_kill", true).faults).toEqual(faultKinds);
  });

  it("keeps the last kind allowed", () => {
    const one = faultKinds
      .slice(1)
      .reduce((current, kind) => withFault(current, kind, false), form);

    expect(one.faults).toEqual(["pod_kill"]);
    expect(withFault(one, "pod_kill", false)).toBe(one);
    expect(withFault(one, "bad_config", true).faults).toEqual([
      "pod_kill",
      "bad_config",
    ]);
  });

  it("leaves the original form untouched", () => {
    const before = structuredClone(form);

    withFault(form, "cpu_stress", false);

    expect(form).toEqual(before);
  });
});

describe("game mode", () => {
  const form = matchFormFrom(catalogueWith({}));

  it("sets the rules, Blue's budget and every fault with Max", () => {
    const fewer = withFault(form, "pod_kill", false);
    const max = withPreset(fewer, "max");
    expect(max.rules).toEqual(rulesOf("max"));
    expect(max.blueBudget).toEqual({ tool_calls: 50, actions: 8 });
    expect(max.faults).toEqual(faultKinds);
    // Back to the standard rules: the standard budget, the faults kept.
    const standard = withPreset(max, "standard");
    expect(standard.rules).toEqual(rulesOf("standard"));
    expect(standard.blueBudget).toEqual({ tool_calls: 30, actions: 4 });
  });

  it("makes the rules custom when one rule or the budget changes", () => {
    const max = withPreset(form, "max");
    const changed = withRule(max, { max_faults: 1 });
    expect(changed.rules).toEqual({
      ...rulesOf("max"),
      max_faults: 1,
      preset: "custom",
    });
    expect(withBlueBudget(max, { actions: 4 }).rules.preset).toBe("custom");
    expect(withPreset(changed, "custom").rules).toEqual(changed.rules);
  });

  it("allows every fault at once", () => {
    const one = faultKinds
      .slice(1)
      .reduce((current, kind) => withFault(current, kind, false), form);
    expect(one.faults).toHaveLength(1);
    expect(withAllFaults(one).faults).toEqual(faultKinds);
  });
});
