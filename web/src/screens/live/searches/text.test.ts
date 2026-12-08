import { describe, expect, it } from "vitest";
import {
  PREVIEW_CHARS,
  PREVIEW_LINES,
  clip,
  multiLine,
  previewOutput,
  singleLine,
} from "./text.ts";

describe("singleLine", () => {
  it("leaves printable text alone, accents and symbols included", () => {
    const text = 'gateway 660 ms · tasks → notifier (×14) "été" <b>';

    expect(singleLine(text)).toBe(text);
  });

  it("escapes line breaks and tabs", () => {
    expect(singleLine("a\nb\r\nc\td")).toBe("a\\nb\\r\\nc\\td");
  });

  it("escapes controls, bidirectional overrides and zero-width characters", () => {
    expect(singleLine("\u001b[31mred")).toBe("\\u{1b}[31mred");
    expect(singleLine("a\u0000b\u0008c\u007f")).toBe("a\\u{0}b\\u{8}c\\u{7f}");
    expect(singleLine("‮evil‬ ⁦x⁩")).toBe(
      "\\u{202e}evil\\u{202c} \\u{2066}x\\u{2069}",
    );
    expect(singleLine("a​b﻿c d e")).toBe(
      "a\\u{200b}b\\u{feff}c\\u{2028}d\\u{2029}e",
    );
  });
});

describe("multiLine", () => {
  it("keeps line breaks and tabs", () => {
    expect(multiLine("NAME\tREADY\ntasks\t1/1")).toBe(
      "NAME\tREADY\ntasks\t1/1",
    );
  });

  it("turns every kind of line end into a line break", () => {
    expect(multiLine("a\r\nb\rc\nd")).toBe("a\nb\nc\nd");
  });

  it("escapes what could hide or reorder the text", () => {
    expect(multiLine("ok\u001b[2K‮gnorw")).toBe("ok\\u{1b}[2K\\u{202e}gnorw");
  });
});

describe("clip", () => {
  it("keeps a text that fits", () => {
    expect(clip("tasks", 5)).toBe("tasks");
  });

  it("cuts a longer one to the length, ellipsis included", () => {
    expect(clip("notifier", 5)).toBe("noti…");
  });

  it("does not cut a character in two", () => {
    expect(clip("ab😀cd", 4)).toBe("ab…");
  });
});

describe("previewOutput", () => {
  it("shows a short output whole", () => {
    expect(previewOutput("5/5 Running · no restart")).toEqual({
      shown: "5/5 Running · no restart",
      hidden: 0,
    });
    expect(previewOutput("a\nb\nc")).toEqual({ shown: "a\nb\nc", hidden: 0 });
  });

  it("shows the first lines of a long one and counts the rest", () => {
    const output = "one\ntwo\nthree\nfour\nfive";

    expect(PREVIEW_LINES).toBe(3);
    expect(previewOutput(output)).toEqual({
      shown: "one\ntwo\nthree",
      hidden: "\nfour\nfive".length,
    });
  });

  it("limits one long line to its first characters", () => {
    const output = "x".repeat(2000);
    const { shown, hidden } = previewOutput(output);

    expect(shown).toBe("x".repeat(PREVIEW_CHARS));
    expect(hidden).toBe(2000 - PREVIEW_CHARS);
  });

  it("does not end the preview on blank lines", () => {
    expect(previewOutput("one\n\n\nfour")).toEqual({
      shown: "one",
      hidden: "\n\n\nfour".length,
    });
  });
});
