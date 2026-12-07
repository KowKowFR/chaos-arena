import { describe, expect, it } from "vitest";
import {
  defaultMatchForm,
  withConnection,
  withSideKind,
  withSideModel,
  type MatchForm,
} from "./matchForm.ts";
import { toTournamentConfig } from "./tournamentConfig.ts";

describe("toTournamentConfig", () => {
  it("sends the defaults as Sonnet against Opus on plan API credits", () => {
    expect(toTournamentConfig(defaultMatchForm)).toEqual({
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
      connection: "api_credits",
    });
  });

  // The three matchups a tournament compares (ROADMAP.md M6-02).
  it.each<{ matchup: string; form: MatchForm; red: object; blue: object }>([
    {
      matchup: "Red AI vs Blue AI",
      form: defaultMatchForm,
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    },
    {
      matchup: "Red AI vs Blue runbook",
      form: withSideKind(defaultMatchForm, "blue", "baseline"),
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "baseline", baseline: "runbook" },
    },
    {
      matchup: "random Red vs Blue AI",
      form: withSideKind(defaultMatchForm, "red", "baseline"),
      red: { kind: "baseline", baseline: "random" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    },
  ])("expresses $matchup", ({ form, red, blue }) => {
    const config = toTournamentConfig(form);

    expect(config.red).toEqual(red);
    expect(config.blue).toEqual(blue);
  });

  it("sends no model for a side that plays its baseline", () => {
    const form = withSideKind(
      withSideModel(defaultMatchForm, "red", "claude-haiku-5-5"),
      "red",
      "baseline",
    );

    expect(toTournamentConfig(form).red).not.toHaveProperty("model");
  });

  it("sends the model picked for each side", () => {
    const form = withSideModel(
      withSideModel(defaultMatchForm, "red", "claude-fable-5-2"),
      "blue",
      "ollama",
    );

    expect(toTournamentConfig(form)).toMatchObject({
      red: { kind: "ai", model: "claude-fable-5-2" },
      blue: { kind: "ai", model: "ollama" },
    });
  });

  it.each(["api_credits", "claude_code_session", "local_ollama"] as const)(
    "sends the %s connection mode",
    (mode) => {
      expect(
        toTournamentConfig(withConnection(defaultMatchForm, mode)).connection,
      ).toBe(mode);
    },
  );

  it("can run both baselines against each other", () => {
    const form = withSideKind(
      withSideKind(defaultMatchForm, "red", "baseline"),
      "blue",
      "baseline",
    );

    expect(toTournamentConfig(form)).toEqual({
      red: { kind: "baseline", baseline: "random" },
      blue: { kind: "baseline", baseline: "runbook" },
      connection: "api_credits",
    });
  });
});
