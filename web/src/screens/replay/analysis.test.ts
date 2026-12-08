import { describe, expect, it } from "vitest";
import { analysisParagraphs } from "./analysis.ts";
import { LOST } from "./fixtures.ts";

describe("analysisParagraphs", () => {
  it("splits the analysis of the sample on its blank line", () => {
    expect(analysisParagraphs(LOST.analysis ?? "")).toEqual([
      "Blue saw the errors of tasks and blamed it twice. The fault was on the link to notifier: the logs showed outgoing timeouts, not internal errors.",
      "Prompt fix: compare the incoming and the outgoing errors of a service before blaming it.",
    ]);
  });

  it("keeps a line break inside a paragraph and drops blank ones", () => {
    expect(analysisParagraphs("one\ntwo\r\n\r\n \n\nthree\n  \n")).toEqual([
      "one\ntwo",
      "three",
    ]);
  });

  it("has no paragraph for a blank analysis", () => {
    expect(analysisParagraphs("")).toEqual([]);
    expect(analysisParagraphs(" \n\n ")).toEqual([]);
  });

  it("keeps markup as text and escapes what could hide text", () => {
    expect(analysisParagraphs("<script>x</script>\u0007")).toEqual([
      "<script>x</script>\\u{7}",
    ]);
  });
});
