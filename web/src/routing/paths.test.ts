import { describe, expect, it } from "vitest";
import { paths, replayPath, resultsPath } from "./paths.ts";

describe("paths", () => {
  it("gives every screen a distinct absolute path", () => {
    const all = Object.values(paths);

    expect(new Set(all).size).toBe(all.length);
    for (const path of all) {
      expect(path).toMatch(/^\/[a-z-]*$/);
    }
  });

  it("builds the results path of a tournament", () => {
    expect(resultsPath("4")).toBe("/results/4");
  });

  it("builds the replay path of a round", () => {
    expect(replayPath("round-05")).toBe("/replay/round-05");
  });

  it("escapes ids so they stay one path segment", () => {
    expect(resultsPath("a/b")).toBe("/results/a%2Fb");
    expect(replayPath("a b?c")).toBe("/replay/a%20b%3Fc");
  });
});
