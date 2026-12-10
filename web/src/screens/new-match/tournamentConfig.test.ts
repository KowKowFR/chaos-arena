import { describe, expect, it } from "vitest";
import type { TournamentConfig } from "../../types/index.ts";
import {
  matchFormFrom,
  withAlternateRoles,
  withConnection,
  withSideKind,
  withSideModel,
  type MatchForm,
  withAllDefences,
  withDefence,
} from "./matchForm.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";
import { toTournamentConfig } from "./tournamentConfig.ts";

const catalogue = sampleCatalogue();
const form = matchFormFrom(catalogue);
const config = (changed: MatchForm) => toTournamentConfig(changed, catalogue);

const SONNET = {
  kind: "ai",
  model: "claude-sonnet-5-5",
  connection: "api_credits",
} as const;
const OPUS = {
  kind: "ai",
  model: "claude-opus-5-5",
  connection: "api_credits",
} as const;

describe("toTournamentConfig", () => {
  it("sends the default configuration of the catalogue as it came", () => {
    const sent: TournamentConfig = config(form);

    expect(sent).toEqual(catalogue.default_config);
    expect(Object.keys(sent)).toEqual([
      "name",
      "series",
      "red",
      "blue",
      "rounds",
      "max_round_duration_ms",
      "blue_budget",
      "faults",
      "alternate_roles",
      "rules",
    ]);
  });

  it("sends the swap of roles as chosen", () => {
    expect(config(form).alternate_roles).toBe(false);
    expect(config(withAlternateRoles(form, true)).alternate_roles).toBe(true);
  });

  // The three matchups a tournament compares (ROADMAP.md M6-02).
  it.each<{ matchup: string; form: MatchForm; red: object; blue: object }>([
    { matchup: "Red IA contre Blue IA", form, red: SONNET, blue: OPUS },
    {
      matchup: "Red AI vs Blue runbook",
      form: withSideKind(form, "blue", "baseline"),
      red: SONNET,
      blue: { kind: "runbook" },
    },
    {
      matchup: "random Red vs Blue AI",
      form: withSideKind(form, "red", "baseline"),
      red: { kind: "random", seed: null },
      blue: OPUS,
    },
  ])("expresses $matchup", ({ form, red, blue }) => {
    const sent = config(form);

    expect(sent.red).toEqual(red);
    expect(sent.blue).toEqual(blue);
  });

  it("sends no model for a side that plays its baseline", () => {
    const sent = config(
      withSideKind(
        withSideModel(form, "red", "claude-haiku-5-5"),
        "red",
        "baseline",
      ),
    );

    expect(sent.red).toEqual({ kind: "random", seed: null });
  });

  it("sends the model picked for each side", () => {
    const sent = config(
      withSideModel(
        withSideModel(form, "red", "claude-fable-5-2"),
        "blue",
        "claude-haiku-5-5",
      ),
    );

    expect(sent).toMatchObject({
      red: { kind: "ai", model: "claude-fable-5-2" },
      blue: { kind: "ai", model: "claude-haiku-5-5" },
    });
  });

  it("puts the connection of the form in each AI player", () => {
    const sent = config(withConnection(form, "claude_code_session"));

    expect(sent.red).toEqual({ ...SONNET, connection: "claude_code_session" });
    expect(sent.blue).toEqual({ ...OPUS, connection: "claude_code_session" });
  });

  it("plays a model the connection offers, and the pick again once it is offered", () => {
    const local = withConnection(form, "local_ollama");

    expect(config(local)).toMatchObject({
      red: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
      blue: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
    });
    expect(config(withConnection(local, "api_credits"))).toMatchObject({
      red: SONNET,
      blue: OPUS,
    });
  });

  it("gives a side switched to AI the first model its connection offers", () => {
    const baselines = matchFormFrom(
      catalogueWith({
        defaults: {
          red: { kind: "random", seed: null },
          blue: { kind: "runbook" },
        },
      }),
    );

    expect(config(withSideKind(baselines, "blue", "ai")).blue).toEqual({
      kind: "ai",
      model: "claude-opus-5-5",
      connection: "api_credits",
    });
  });

  it("can run both baselines against each other", () => {
    const sent = config(
      withSideKind(withSideKind(form, "red", "baseline"), "blue", "baseline"),
    );

    expect(sent).toEqual({
      ...catalogue.default_config,
      red: { kind: "random", seed: null },
      blue: { kind: "runbook" },
    });
  });

  it("does not share the list of faults with the form", () => {
    expect(config(form).faults).not.toBe(form.faults);
    expect(config(form).faults).toEqual(form.faults);
  });
});

describe("toTournamentConfig, the preventive defences", () => {
  it("leaves them out when none is on, and sends them otherwise", () => {
    expect(config(form)).not.toHaveProperty("defences");

    const one = withDefence(form, "notify_queue", true);
    expect(config(one).defences).toEqual({
      spare_copies: false,
      notify_queue: true,
      config_guard: false,
    });
    expect(config(withAllDefences(form)).defences).toEqual({
      spare_copies: true,
      notify_queue: true,
      config_guard: true,
    });
  });
});
