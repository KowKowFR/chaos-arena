import { describe, expect, it } from "vitest";
import { messages } from "../../i18n/index.ts";
import type {
  Connection,
  ModelCatalogue,
  TournamentConfig,
} from "../../types/index.ts";
import {
  catalogueProblems,
  configProblems,
  describeProblem,
  launchProblems,
  MAX_LABEL_CHARS,
  MAX_ROUNDS,
  MIN_ROUNDS,
  problemTexts,
  type ConfigProblem,
} from "./problems.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

const catalogue = sampleCatalogue();
const valid = catalogue.default_config;
const configWith = (changes: Partial<TournamentConfig>): TournamentConfig => ({
  ...valid,
  ...changes,
});
const ai = (model: string, connection: Connection = "api_credits") =>
  ({ kind: "ai", model, connection }) as const;

describe("configProblems (TournamentConfig::problems)", () => {
  it("finds nothing in the default configuration of the catalogue", () => {
    expect(configProblems(valid)).toEqual([]);
  });

  it("bounds the rounds from 1 to 20", () => {
    expect([MIN_ROUNDS, MAX_ROUNDS]).toEqual([1, 20]);
    for (const rounds of [1, 5, 10, 20]) {
      expect(configProblems(configWith({ rounds })), String(rounds)).toEqual(
        [],
      );
    }
    for (const rounds of [0, 21, 40, 2.5]) {
      expect(configProblems(configWith({ rounds })), String(rounds)).toEqual([
        { rule: "rounds", rounds },
      ]);
    }
  });

  it("refuses a round that may not last at all", () => {
    expect(configProblems(configWith({ max_round_duration_ms: 0 }))).toEqual([
      { rule: "round_duration" },
    ]);
    expect(configProblems(configWith({ max_round_duration_ms: 1 }))).toEqual(
      [],
    );
  });

  it("needs at least one tool call for Blue, and accepts no action", () => {
    expect(
      configProblems(
        configWith({ blue_budget: { tool_calls: 0, actions: 4 } }),
      ),
    ).toEqual([{ rule: "tool_calls" }]);
    expect(
      configProblems(
        configWith({ blue_budget: { tool_calls: 1, actions: 0 } }),
      ),
    ).toEqual([]);
  });

  it("needs at least one fault", () => {
    expect(configProblems(configWith({ faults: [] }))).toEqual([
      { rule: "no_fault" },
    ]);
    expect(configProblems(configWith({ faults: ["pod_kill"] }))).toEqual([]);
  });

  it("refuses a blank model, for an AI player only", () => {
    expect(configProblems(configWith({ red: ai(" "), blue: ai("") }))).toEqual([
      { rule: "blank_model", side: "red" },
      { rule: "blank_model", side: "blue" },
    ]);
    expect(
      configProblems(
        configWith({
          red: { kind: "random", seed: null },
          blue: { kind: "runbook" },
        }),
      ),
    ).toEqual([]);
  });

  it("bounds a name or a series that is set: not blank, 64 characters at most", () => {
    const longest = "é".repeat(MAX_LABEL_CHARS);

    expect(
      configProblems(configWith({ name: longest, series: "december-eval" })),
    ).toEqual([]);
    expect(
      configProblems(configWith({ name: "  ", series: `${longest}x` })),
    ).toEqual([
      { rule: "label", field: "name" },
      { rule: "label", field: "series" },
    ]);
    // Characters, not UTF-16 units: 64 emoji are 128 units.
    expect(configProblems(configWith({ name: "🟥".repeat(64) }))).toEqual([]);
  });

  it("lists every broken rule, in the order of the fields", () => {
    expect(
      configProblems({
        name: "",
        series: null,
        red: ai(""),
        blue: { kind: "runbook" },
        rounds: 0,
        max_round_duration_ms: 0,
        blue_budget: { tool_calls: 0, actions: 0 },
        faults: [],
        alternate_roles: true,
        rules: {
          preset: "standard",
          max_faults: 2,
          intensity: "full",
          referee_repairs: true,
          relaxed_pairs: false,
        },
      }).map((problem) => problem.rule),
    ).toEqual([
      "label",
      "blank_model",
      "rounds",
      "round_duration",
      "tool_calls",
      "no_fault",
      "alternate_roles_need_models",
    ]);
  });

  it("needs two AI players and an even number of rounds to swap roles", () => {
    const swapped = (rounds: number) =>
      configWith({ alternate_roles: true, rounds });
    expect(configProblems(swapped(10))).toEqual([]);
    expect(configProblems(swapped(5))).toEqual([
      { rule: "alternate_roles_odd_rounds", rounds: 5 },
    ]);
    expect(
      configProblems({ ...swapped(10), blue: { kind: "runbook" } }),
    ).toEqual([{ rule: "alternate_roles_need_models" }]);
    expect(
      describeProblem({ rule: "alternate_roles_odd_rounds", rounds: 5 }),
    ).toBe(messages.newMatch.problems.alternateRolesOddRounds(5));
    expect(describeProblem({ rule: "alternate_roles_need_models" })).toBe(
      messages.newMatch.problems.alternateRolesNeedModels,
    );
  });
});

describe("catalogueProblems (ModelCatalogue::problems)", () => {
  it("finds nothing in the default configuration of the catalogue", () => {
    expect(catalogueProblems(catalogue, valid)).toEqual([]);
  });

  it("checks that the model is in the catalogue, then that the connection offers it", () => {
    const config = configWith({
      red: ai("gpt-9"),
      blue: ai("llama3.3"),
    });

    expect(catalogueProblems(catalogue, config)).toEqual([
      { rule: "unknown_model", side: "red", model: "gpt-9" },
      {
        rule: "model_not_on_connection",
        side: "blue",
        model: "llama3.3",
        connection: "api_credits",
      },
    ]);
  });

  it("checks that the referee can use the connection", () => {
    const config = configWith({
      red: { kind: "random", seed: null },
      blue: ai("llama3.3", "local_ollama"),
    });

    expect(catalogueProblems(catalogue, config)).toEqual([
      {
        rule: "connection_unavailable",
        side: "blue",
        connection: "local_ollama",
      },
    ]);
  });

  it("needs nothing from the catalogue for the baselines", () => {
    const empty: ModelCatalogue = { ...catalogue, models: [], connections: [] };

    expect(
      catalogueProblems(
        empty,
        configWith({
          red: { kind: "random", seed: 1 },
          blue: { kind: "runbook" },
        }),
      ),
    ).toEqual([]);
  });
});

describe("launchProblems", () => {
  it("is empty for a configuration the referee should accept", () => {
    expect(launchProblems(valid, catalogue)).toEqual([]);
  });

  it("checks the configuration first, and the catalogue only when it holds, as the referee does", () => {
    const unknown = configWith({ red: ai("gpt-9") });

    expect(
      launchProblems(configWith({ ...unknown, rounds: 0 }), catalogue),
    ).toEqual([{ rule: "rounds", rounds: 0 }]);
    expect(launchProblems(unknown, catalogue)).toEqual([
      { rule: "unknown_model", side: "red", model: "gpt-9" },
    ]);
  });
});

describe("describeProblem", () => {
  it.each<[ConfigProblem, string]>([
    [
      { rule: "label", field: "name" },
      "Le nom du match ne doit pas être vide et doit compter au plus 64 caractères.",
    ],
    [{ rule: "blank_model", side: "blue" }, "Choisissez un modèle pour Blue."],
    [
      { rule: "rounds", rounds: 40 },
      "Un match compte de 1 à 20 manches, pas 40.",
    ],
    [
      { rule: "round_duration" },
      "La durée max d'une manche doit être supérieure à zéro.",
    ],
    [
      { rule: "tool_calls" },
      "Le budget de Blue doit permettre au moins un appel.",
    ],
    [{ rule: "no_fault" }, "Autorisez au moins une panne."],
    [
      { rule: "unknown_model", side: "red", model: "gpt-9" },
      "Red joue gpt-9, un modèle que l'arbitre ne propose pas.",
    ],
    [
      {
        rule: "model_not_on_connection",
        side: "red",
        model: "claude-opus-5-5",
        connection: "local_ollama",
      },
      "La connexion « Ollama en local » ne propose aucun modèle : choisissez-en une autre.",
    ],
    [
      {
        rule: "connection_unavailable",
        side: "blue",
        connection: "api_credits",
      },
      "La connexion « Crédits API du forfait » est indisponible sur l'arbitre : choisissez-en une autre.",
    ],
  ])("says what to do about %o", (problem, text) => {
    expect(describeProblem(problem)).toBe(text);
  });
});

describe("problemTexts", () => {
  it("says each sentence once, though both sides break the rule", () => {
    const offline = catalogueWith({ available: { api_credits: false } });

    expect(problemTexts(offline.default_config, offline)).toEqual([
      "La connexion « Crédits API du forfait » est indisponible sur l'arbitre : choisissez-en une autre.",
    ]);
  });
});
