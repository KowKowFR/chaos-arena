import { describe, expect, it } from "vitest";
import type { ModelCatalogue } from "../../types/index.ts";
import {
  findModel,
  firstAvailableConnection,
  isAvailable,
  isOffered,
  playedModel,
  speedBars,
} from "./models.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

const catalogue = sampleCatalogue();
const model = (id: string) => {
  const found = findModel(catalogue, id);
  if (found === undefined) {
    throw new Error(`no model ${id} in the sample catalogue`);
  }
  return found;
};

describe("findModel", () => {
  it("finds a model of the catalogue by id, and nothing else", () => {
    expect(model("llama3.3").name).toBe("Local model (Ollama)");
    expect(findModel(catalogue, "ollama")).toBeUndefined();
    expect(findModel(catalogue, "")).toBeUndefined();
  });
});

describe("isOffered", () => {
  it("follows the connections the catalogue lists for the model", () => {
    expect(isOffered(model("claude-opus-5-5"), "api_credits")).toBe(true);
    expect(isOffered(model("claude-opus-5-5"), "claude_code_session")).toBe(
      true,
    );
    expect(isOffered(model("claude-opus-5-5"), "local_ollama")).toBe(false);
    expect(isOffered(model("llama3.3"), "local_ollama")).toBe(true);
    expect(isOffered(model("llama3.3"), "api_credits")).toBe(false);
  });
});

describe("isAvailable", () => {
  it("is true for a connection the catalogue lists as available only", () => {
    expect(isAvailable(catalogue, "api_credits")).toBe(true);
    expect(isAvailable(catalogue, "local_ollama")).toBe(false);
    expect(isAvailable({ ...catalogue, connections: [] }, "api_credits")).toBe(
      false,
    );
  });
});

describe("firstAvailableConnection", () => {
  it("is the first available connection, in catalogue order", () => {
    expect(firstAvailableConnection(catalogue)).toBe("api_credits");
    expect(
      firstAvailableConnection(
        catalogueWith({ available: { api_credits: false } }),
      ),
    ).toBe("claude_code_session");
    expect(
      firstAvailableConnection(
        catalogueWith({
          available: { api_credits: false, claude_code_session: false },
        }),
      ),
    ).toBeUndefined();
  });
});

describe("playedModel", () => {
  it("is the pick when the connection offers it", () => {
    expect(playedModel(catalogue, "api_credits", "claude-haiku-5-5")).toBe(
      "claude-haiku-5-5",
    );
    expect(playedModel(catalogue, "local_ollama", "llama3.3")).toBe("llama3.3");
  });

  it("is the first model the connection offers otherwise", () => {
    expect(playedModel(catalogue, "local_ollama", "claude-haiku-5-5")).toBe(
      "llama3.3",
    );
    expect(playedModel(catalogue, "api_credits", "llama3.3")).toBe(
      "claude-opus-5-5",
    );
    expect(playedModel(catalogue, "api_credits", "")).toBe("claude-opus-5-5");
    expect(playedModel(catalogue, "api_credits", "gpt-9")).toBe(
      "claude-opus-5-5",
    );
  });

  it("is the pick when the connection offers no model at all", () => {
    const claudeOnly: ModelCatalogue = {
      ...catalogue,
      models: catalogue.models.filter((info) => info.id !== "llama3.3"),
    };

    expect(playedModel(claudeOnly, "local_ollama", "claude-haiku-5-5")).toBe(
      "claude-haiku-5-5",
    );
    expect(playedModel({ ...catalogue, models: [] }, "api_credits", "")).toBe(
      "",
    );
  });
});

describe("speedBars", () => {
  it("gives one, two or three bars", () => {
    expect(catalogue.models.map((info) => speedBars[info.speed])).toEqual([
      1, 2, 3, 1, 1,
    ]);
  });
});
