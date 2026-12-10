import { describe, expect, it } from "vitest";
import { searchFor, stepAnchor, viewOf } from "./viewMode.ts";

describe("view mode", () => {
  it("is simple unless the URL asks for the technical view", () => {
    expect(viewOf(new URLSearchParams(""))).toBe("simple");
    expect(viewOf(new URLSearchParams("vue=technique"))).toBe("technical");
  });

  it("keeps the other parameters when it changes", () => {
    const params = new URLSearchParams("demo=1");
    expect(searchFor(params, "technical")).toBe("?demo=1&vue=technique");
    expect(searchFor(new URLSearchParams("vue=technique"), "simple")).toBe("");
    expect(stepAnchor("blue", 12)).toBe("step-blue-12");
  });
});
