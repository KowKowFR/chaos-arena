import { describe, expect, it } from "vitest";
import type { ModelCatalogue, TournamentConfig } from "../../types/index.ts";
import { estimate } from "./estimate.ts";
import { sampleCatalogue } from "./testing.ts";

// The cases of `ModelCatalogue::estimate` in Rust
// (crates/common/src/read_api/models.rs), on the same sample catalogue:
// 1 080 000 ms per round; per round as Red / as Blue, Opus 120 000 / 430 000,
// Sonnet 80 000 / 290 000, Haiku 30 000 / 110 000; no cost for llama3.3.

const catalogue = sampleCatalogue();
const configWith = (changes: Partial<TournamentConfig>): TournamentConfig => ({
  ...catalogue.default_config,
  ...changes,
});

describe("estimate", () => {
  it("multiplies the per-round numbers of the catalogue by the rounds", () => {
    // Red on Sonnet, Blue on Opus, both on the API credits.
    expect(estimate(catalogue, configWith({ rounds: 10 }))).toEqual({
      duration_ms: 10 * 1_080_000,
      credits_micro_usd: 10 * (80_000 + 430_000),
    });
    expect(estimate(catalogue, catalogue.default_config)).toEqual({
      duration_ms: 20 * 1_080_000,
      credits_micro_usd: 20 * (80_000 + 430_000),
    });
  });

  it("takes the cost of each model for the side it plays", () => {
    const swapped = configWith({
      rounds: 5,
      red: { kind: "ai", model: "claude-opus-5-5", connection: "api_credits" },
      blue: {
        kind: "ai",
        model: "claude-haiku-5-5",
        connection: "api_credits",
      },
    });

    expect(estimate(catalogue, swapped).credits_micro_usd).toBe(
      5 * (120_000 + 110_000),
    );
  });

  it("prices each model in both roles when the roles alternate", () => {
    const headToHead = configWith({
      rounds: 5,
      alternate_roles: true,
      red: { kind: "ai", model: "claude-opus-5-5", connection: "api_credits" },
      blue: {
        kind: "ai",
        model: "claude-haiku-5-5",
        connection: "api_credits",
      },
    });

    // Rounds 1, 3, 5: Opus attacks, Haiku defends. Rounds 2, 4: the reverse.
    expect(estimate(catalogue, headToHead).credits_micro_usd).toBe(
      3 * (120_000 + 110_000) + 2 * (30_000 + 430_000),
    );
  });

  it("counts no credits for a baseline", () => {
    expect(
      estimate(catalogue, configWith({ blue: { kind: "runbook" } }))
        .credits_micro_usd,
    ).toBe(20 * 80_000);
    expect(
      estimate(
        catalogue,
        configWith({
          red: { kind: "random", seed: null },
          blue: { kind: "runbook" },
        }),
      ),
    ).toEqual({ duration_ms: 20 * 1_080_000, credits_micro_usd: 0 });
  });

  it("counts no credits off the API credits: a Claude Code session, Ollama", () => {
    const session = configWith({
      red: {
        kind: "ai",
        model: "claude-sonnet-5-5",
        connection: "claude_code_session",
      },
      blue: {
        kind: "ai",
        model: "claude-opus-5-5",
        connection: "claude_code_session",
      },
    });
    const local = configWith({
      red: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
      blue: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
    });

    expect(estimate(catalogue, session).credits_micro_usd).toBe(0);
    // llama3.3 has no cost, which does not matter off the API credits.
    expect(estimate(catalogue, local).credits_micro_usd).toBe(0);
  });

  it("has no credits estimate when a needed cost is missing or its model unknown", () => {
    expect(
      estimate(
        catalogue,
        configWith({
          red: { kind: "ai", model: "gpt-9", connection: "api_credits" },
        }),
      ).credits_micro_usd,
    ).toBeNull();
    expect(
      estimate(
        catalogue,
        configWith({
          blue: { kind: "ai", model: "llama3.3", connection: "api_credits" },
        }),
      ).credits_micro_usd,
    ).toBeNull();
  });

  it("has no duration estimate without the duration of a round", () => {
    const silent: ModelCatalogue = {
      ...catalogue,
      round_duration_estimate_ms: null,
    };

    expect(estimate(silent, catalogue.default_config)).toEqual({
      duration_ms: null,
      credits_micro_usd: 20 * (80_000 + 430_000),
    });
  });

  it("has nothing to say without the numbers of the referee", () => {
    const silent: ModelCatalogue = {
      ...catalogue,
      round_duration_estimate_ms: null,
      models: catalogue.models.map((model) => ({
        ...model,
        round_cost_as_red_micro_usd: null,
        round_cost_as_blue_micro_usd: null,
      })),
    };

    expect(estimate(silent, catalogue.default_config)).toEqual({
      duration_ms: null,
      credits_micro_usd: null,
    });
  });
});
