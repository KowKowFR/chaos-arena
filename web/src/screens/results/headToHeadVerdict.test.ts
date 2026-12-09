import { describe, expect, it } from "vitest";
import { messages } from "../../i18n/index.ts";
import { samples } from "../../types/generated/samples.ts";
import type { HeadToHead } from "../../types/index.ts";
import { verdictOf } from "./headToHeadVerdict.ts";

const t = messages.results.headToHead;

const compared = samples.HeadToHead[0] as HeadToHead;

describe("verdictOf", () => {
  it("names the model that won, whichever it is", () => {
    expect(verdictOf(compared)).toBe(t.winner("claude-opus-5-5"));
    expect(verdictOf({ ...compared, winner: "a" })).toBe(
      t.winner("claude-sonnet-5-5"),
    );
  });

  it("says when it is a draw", () => {
    expect(verdictOf({ ...compared, winner: null })).toBe(t.draw);
  });
});
