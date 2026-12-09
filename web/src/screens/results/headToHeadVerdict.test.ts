import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type { HeadToHead } from "../../types/index.ts";
import { verdictOf } from "./headToHeadVerdict.ts";

const compared = samples.HeadToHead[0] as HeadToHead;

describe("verdictOf", () => {
  it("names the model that won, whichever it is", () => {
    expect(verdictOf(compared)).toBe("Winner: claude-opus-5-5");
    expect(verdictOf({ ...compared, winner: "a" })).toBe(
      "Winner: claude-sonnet-5-5",
    );
  });

  it("says when it is a draw", () => {
    expect(verdictOf({ ...compared, winner: null })).toBe(
      "Draw: neither model is ahead",
    );
  });
});
