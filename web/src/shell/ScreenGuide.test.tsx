import { describe, expect, it } from "vitest";
import { screenOf } from "./screenGuide.ts";

describe("screenOf", () => {
  it("is the screen of the first segment of the path", () => {
    expect(screenOf("/results/4")).toBe("results");
    expect(screenOf("/new-match")).toBe("new-match");
    expect(screenOf("/live")).toBe("live");
    expect(screenOf("/replay/abc")).toBe("replay");
    expect(screenOf("/usage")).toBe("usage");
  });

  it("is nobody on a screen without a sentence", () => {
    expect(screenOf("/")).toBeNull();
    expect(screenOf("/brand")).toBeNull();
    expect(screenOf("/toString")).toBeNull();
  });
});
