import { describe, expect, it } from "vitest";
import { messages } from "../../i18n/index.ts";
import {
  connectionModes,
  defaultMatchForm,
  playerKinds,
  withConnection,
  withSideKind,
  withSideModel,
} from "./matchForm.ts";
import { baselines, models } from "./models.ts";

describe("model list", () => {
  it("offers the four Claude models and the local one, in the order of the design", () => {
    expect(models.map((model) => model.id)).toEqual([
      "claude-opus-5-5",
      "claude-sonnet-5-5",
      "claude-haiku-5-5",
      "claude-fable-5-2",
      "ollama",
    ]);
    expect(models.map((model) => model.provider)).toEqual([
      "claude",
      "claude",
      "claude",
      "claude",
      "ollama",
    ]);
  });

  it("has a name, a badge and a description for every model and baseline", () => {
    for (const model of models) {
      const copy = messages.newMatch.models[model.id];
      expect(copy.name, model.id).toBeTruthy();
      expect(copy.badge, model.id).toBeTruthy();
      expect(copy.description, model.id).toBeTruthy();
    }
    for (const baseline of Object.values(baselines)) {
      expect(messages.newMatch.baselines[baseline].name).toBeTruthy();
    }
  });

  it("gives Red the random baseline and Blue the runbook", () => {
    expect(baselines).toEqual({ red: "random", blue: "runbook" });
  });
});

describe("defaultMatchForm", () => {
  it("opens on Red = Sonnet 5.5 and Blue = Opus 5.5, both played by an AI", () => {
    expect(defaultMatchForm.sides).toEqual({
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    });
  });

  it("opens on the recommended connection mode, listed first", () => {
    expect(defaultMatchForm.connection).toBe("api_credits");
    expect(connectionModes[0]).toBe("api_credits");
  });

  it("lists AI before Baseline", () => {
    expect(playerKinds).toEqual(["ai", "baseline"]);
  });
});

describe("withSideKind", () => {
  it("switches one side and keeps its model for the way back", () => {
    const baseline = withSideKind(defaultMatchForm, "red", "baseline");

    expect(baseline.sides.red).toEqual({
      kind: "baseline",
      model: "claude-sonnet-5-5",
    });
    expect(withSideKind(baseline, "red", "ai")).toEqual(defaultMatchForm);
  });

  it("leaves the other side, the connection and the original form untouched", () => {
    const before = structuredClone(defaultMatchForm);

    const next = withSideKind(defaultMatchForm, "blue", "baseline");

    expect(next.sides.red).toBe(defaultMatchForm.sides.red);
    expect(next.connection).toBe(defaultMatchForm.connection);
    expect(defaultMatchForm).toEqual(before);
  });
});

describe("withSideModel", () => {
  it("picks the model of one side only", () => {
    const next = withSideModel(defaultMatchForm, "blue", "claude-fable-5-2");

    expect(next.sides.blue).toEqual({ kind: "ai", model: "claude-fable-5-2" });
    expect(next.sides.red).toBe(defaultMatchForm.sides.red);
  });

  it("lets both sides play the same model", () => {
    const next = withSideModel(defaultMatchForm, "red", "claude-opus-5-5");

    expect(next.sides.red.model).toBe(next.sides.blue.model);
  });
});

describe("withConnection", () => {
  it("picks the connection mode and keeps the sides", () => {
    const next = withConnection(defaultMatchForm, "local_ollama");

    expect(next.connection).toBe("local_ollama");
    expect(next.sides).toBe(defaultMatchForm.sides);
  });
});
