import { describe, expect, it } from "vitest";
import { samples } from "../types/generated/samples.ts";
import type { ModelCatalogue } from "../types/index.ts";
import { matches, mismatch, type ResponseShape, type Shape } from "./shape.ts";
import {
  errorDetailShape,
  modelCatalogueShape,
  roundLogShape,
  tournamentResultsShape,
  tournamentShape,
  usageReportShape,
} from "./shapes.ts";

describe("the shapes of the responses", () => {
  it.each<[string, ResponseShape<unknown>, readonly unknown[]]>([
    ["ModelCatalogue", modelCatalogueShape, samples.ModelCatalogue],
    ["Tournament", tournamentShape, samples.Tournament],
    ["TournamentResults", tournamentResultsShape, samples.TournamentResults],
    ["RoundLog", roundLogShape, samples.RoundLog],
    ["UsageReport", usageReportShape, samples.UsageReport],
    ["ErrorDetail", errorDetailShape, samples.ErrorDetail],
  ])("accept every %s the Rust serializer wrote", (_, shape, written) => {
    // Through JSON, as a response arrives.
    for (const sample of written) {
      expect(mismatch(JSON.parse(JSON.stringify(sample)), shape)).toBeNull();
    }
  });

  it("list every field of the generated type", () => {
    const fields = (shape: ResponseShape<unknown>) =>
      Object.keys(shape.fields).sort();

    expect(fields(modelCatalogueShape)).toEqual(
      Object.keys(samples.ModelCatalogue[0]).sort(),
    );
    expect(fields(usageReportShape)).toEqual(
      Object.keys(samples.UsageReport[0]).sort(),
    );
    expect(fields(roundLogShape)).toEqual(
      Object.keys(samples.RoundLog[0]).sort(),
    );
  });

  it("cannot be written with a field missing or of the wrong kind", () => {
    // @ts-expect-error `round_duration_estimate_ms` is missing
    const missing: Shape<ModelCatalogue> = {
      models: "array",
      connections: "array",
      default_config: "object",
    };
    const wrongKind: Shape<ModelCatalogue> = {
      models: "array",
      connections: "array",
      default_config: "object",
      // @ts-expect-error the field is nullable
      round_duration_estimate_ms: "number",
    };

    expect([missing, wrongKind]).toHaveLength(2);
  });
});

describe("mismatch", () => {
  const catalogue = samples.ModelCatalogue[0];

  it("names the first field that is not of its kind", () => {
    expect(
      mismatch(
        { ...catalogue, round_duration_estimate_ms: "18 min" },
        modelCatalogueShape,
      ),
    ).toBe(
      "ModelCatalogue.round_duration_estimate_ms: expected number|null, got string",
    );
    expect(mismatch({ ...catalogue, models: null }, modelCatalogueShape)).toBe(
      "ModelCatalogue.models: expected array, got null",
    );
  });

  it("accepts null where the type allows it, and fields it does not know", () => {
    expect(
      mismatch(
        { ...catalogue, round_duration_estimate_ms: null, added_later: 1 },
        modelCatalogueShape,
      ),
    ).toBeNull();
  });

  it.each([
    [null, "null"],
    ["text", "string"],
    [42, "number"],
    [[], "array"],
  ])("refuses %j where an object is expected", (value, kind) => {
    expect(mismatch(value, modelCatalogueShape)).toBe(
      `expected ModelCatalogue (an object), got ${kind}`,
    );
    expect(matches(value, modelCatalogueShape)).toBe(false);
  });
});
