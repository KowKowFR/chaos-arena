import { describe, expect, it } from "vitest";
import { END_SLACK_PX, isAtEnd } from "./useStickToEnd.ts";

// The hook itself is tested through the timeline, in activity/ActivityTimeline.test.tsx.

describe("isAtEnd", () => {
  const log = (scrollTop: number) => ({
    scrollTop,
    clientHeight: 222,
    scrollHeight: 1000,
  });

  it("is true at the very end", () => {
    expect(isAtEnd(log(778))).toBe(true);
  });

  it("is true within the slack, which absorbs fractions of a pixel", () => {
    expect(isAtEnd(log(777.5))).toBe(true);
    expect(isAtEnd(log(778 - END_SLACK_PX))).toBe(true);
  });

  it("is false further up", () => {
    expect(isAtEnd(log(778 - END_SLACK_PX - 1))).toBe(false);
    expect(isAtEnd(log(0))).toBe(false);
  });

  it("is true when everything fits without scrolling", () => {
    const fits = { scrollTop: 0, clientHeight: 222, scrollHeight: 222 };

    expect(isAtEnd(fits)).toBe(true);
    expect(isAtEnd({ ...fits, scrollHeight: 90 })).toBe(true);
  });
});
