import { describe, expect, it } from "vitest";
import type { TournamentConfig } from "../../types/index.ts";
import { estimateLine, playerLabel } from "./summary.ts";
import { sampleCatalogue } from "./testing.ts";

const catalogue = sampleCatalogue();
const configWith = (changes: Partial<TournamentConfig>): TournamentConfig => ({
  ...catalogue.default_config,
  ...changes,
});

describe("playerLabel", () => {
  it("names a model without its family name, as the mockup", () => {
    const config = catalogue.default_config;

    expect(playerLabel(catalogue, config, "red")).toBe("Sonnet 5.5");
    expect(playerLabel(catalogue, config, "blue")).toBe("Opus 5.5");
  });

  it("names the local model by its full name, and an unknown model by its id", () => {
    const config = configWith({
      red: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
      blue: { kind: "ai", model: "gpt-9", connection: "api_credits" },
    });

    expect(playerLabel(catalogue, config, "red")).toBe("Local model (Ollama)");
    expect(playerLabel(catalogue, config, "blue")).toBe("gpt-9");
  });

  it("names the baselines", () => {
    const config = configWith({
      red: { kind: "random", seed: null },
      blue: { kind: "runbook" },
    });

    expect(playerLabel(catalogue, config, "red")).toBe("Red aléatoire");
    expect(playerLabel(catalogue, config, "blue")).toBe("Blue runbook");
  });
});

describe("estimateLine", () => {
  it("gives the rounds, the duration and the credits, as an estimate", () => {
    expect(
      estimateLine(20, {
        duration_ms: 21_600_000,
        credits_micro_usd: 10_200_000,
      }),
    ).toEqual({
      text: "20 manches · environ 6 h · environ 10,20\u00a0$ de crédits",
      estimated: true,
    });
  });

  it("says no credits are consumed when no side plays on the API credits", () => {
    expect(
      estimateLine(5, { duration_ms: 5_400_000, credits_micro_usd: 0 }),
    ).toEqual({
      text: "5 manches · environ 1,5 h · aucun crédit consommé",
      estimated: true,
    });
  });

  it("says what is not estimated, and is no estimate when nothing is", () => {
    expect(
      estimateLine(20, { duration_ms: null, credits_micro_usd: null }),
    ).toEqual({
      text: "20 manches · durée non estimée · crédits non estimés",
      estimated: false,
    });
    expect(
      estimateLine(1, { duration_ms: null, credits_micro_usd: 0 }),
    ).toEqual({
      text: "1 manche · durée non estimée · aucun crédit consommé",
      estimated: false,
    });
  });

  it("is an estimate as soon as one number is", () => {
    expect(
      estimateLine(10, { duration_ms: null, credits_micro_usd: 5_100_000 }),
    ).toEqual({
      text: "10 manches · durée non estimée · environ 5,10\u00a0$ de crédits",
      estimated: true,
    });
    expect(
      estimateLine(10, { duration_ms: 10_800_000, credits_micro_usd: null }),
    ).toEqual({
      text: "10 manches · environ 3 h · crédits non estimés",
      estimated: true,
    });
  });
});
