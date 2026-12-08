import { describe, expect, it } from "vitest";
import { MAX_TEXT_CHARS } from "../../../live/state.ts";
import {
  LAG_TICKS,
  MAX_LINES,
  MAX_LINE_CHARS,
  MIN_STEP,
  overlap,
  receive,
  revealAll,
  sliceWhole,
  start,
  tick,
  type Reasoning,
} from "./reasoning.ts";

/** The text of each line, in order. */
const texts = (state: Reasoning) => state.lines.map((line) => line.text);

/** Everything on screen, the lines separated by a line break. */
function shown(state: Reasoning): string {
  return state.lines
    .slice(0, state.cursor + 1)
    .map((line, index) =>
      index === state.cursor ? line.text.slice(0, state.chars) : line.text,
    )
    .join("\n");
}

/** `state` after `count` ticks. */
function ticks(state: Reasoning, count: number): Reasoning {
  let next = state;
  for (let index = 0; index < count; index += 1) {
    next = tick(next);
  }
  return next;
}

/** The store's own trimming (`appendText` in src/live/state.ts). */
function storeAppend(text: string, delta: string): string {
  const next = text + delta;
  return next.length > MAX_TEXT_CHARS ? next.slice(-MAX_TEXT_CHARS / 2) : next;
}

describe("reasoning: lines", () => {
  it("has no line before anything is written", () => {
    const state = start("");

    expect(state.lines).toEqual([]);
    expect(state.pending).toBe(0);
  });

  it("cuts the text at line breaks, the last line staying open", () => {
    const state = receive(start(""), "Reading the history.\nBlue missed 2");

    expect(texts(state)).toEqual(["Reading the history.", "Blue missed 2"]);
    expect(state.lines.map((line) => line.closed)).toEqual([true, false]);
  });

  it("grows the open line with the next delta, keeping its id", () => {
    const first = receive(start(""), "The p95 ");
    const second = receive(first, "The p95 is above 300 ms.\n");

    expect(texts(second)).toEqual(["The p95 is above 300 ms."]);
    expect(second.lines[0].id).toBe(first.lines[0].id);
    expect(second.lines[0].closed).toBe(true);
  });

  it("skips blank lines and Windows line endings", () => {
    const state = receive(start(""), "First.\r\n\r\n\n  \nSecond.\n");

    expect(texts(state)).toEqual(["First.", "Second."]);
  });

  it("keeps the indentation of a line, even when it arrives on its own", () => {
    let state = receive(start(""), "Plan:\n  ");
    state = receive(state, "Plan:\n  - read the logs\n");

    expect(texts(state)).toEqual(["Plan:", "  - read the logs"]);
  });

  it("gives every line its own increasing id", () => {
    const state = receive(start(""), "a\nb\nc");

    expect(state.lines.map((line) => line.id)).toEqual([0, 1, 2]);
  });

  it("continues a line without line break on the next one past its limit", () => {
    const long = "x".repeat(MAX_LINE_CHARS + 500);

    const state = receive(start(""), long);

    expect(state.lines.map((line) => line.text.length)).toEqual([
      MAX_LINE_CHARS,
      500,
    ]);
    expect(state.lines[0].closed).toBe(true);
    expect(state.lines[1].closed).toBe(false);
  });

  it("does not cut a character outside the basic plane in two", () => {
    const text = "x".repeat(MAX_LINE_CHARS - 1) + "😀" + "end";

    const state = receive(start(""), text);

    expect(state.lines[0].text.endsWith("😀")).toBe(true);
    expect(state.lines[1].text).toBe("end");
  });

  it("keeps the last lines only, and says that earlier ones were dropped", () => {
    const text = Array.from(
      { length: MAX_LINES + 50 },
      (_, index) => `line ${index}`,
    ).join("\n");

    const state = receive(start(""), text);

    expect(state.lines).toHaveLength(MAX_LINES);
    expect(state.lines[0].text).toBe("line 50");
    expect(state.lines.at(-1)?.text).toBe(`line ${MAX_LINES + 49}`);
    expect(state.dropped).toBe(true);
    // What was dropped before being typed is no longer waiting.
    expect(state.pending).toBe(
      state.lines.reduce((sum, line) => sum + line.text.length, 0),
    );
    expect(state.cursor).toBe(0);
    expect(state.chars).toBe(0);
  });

  it("keeps the cursor on its line when older lines are dropped", () => {
    const head = Array.from({ length: MAX_LINES }, (_, i) => `l${i}`).join(
      "\n",
    );
    const typed = start(head);
    expect(typed.cursor).toBe(MAX_LINES - 1);

    const state = receive(typed, `${head}\nnew one\nnew two`);

    expect(state.lines[state.cursor].text).toBe(`l${MAX_LINES - 1}`);
    expect(state.pending).toBe("new one".length + "new two".length);
  });
});

describe("reasoning: following the store", () => {
  it("finds the end of the previous text in an appended one", () => {
    expect(overlap("", "abc")).toBe(0);
    expect(overlap("abc", "abcdef")).toBe(3);
    expect(overlap("abc", "abc")).toBe(3);
  });

  it("finds it in a text the store trimmed", () => {
    const before = "a".repeat(10) + "b".repeat(MAX_TEXT_CHARS - 20);
    const after = storeAppend(before, "c".repeat(100));

    const kept = overlap(before, after);

    expect(after.length).toBe(MAX_TEXT_CHARS / 2);
    expect(kept).toBe(after.length - 100);
    expect(after.slice(kept)).toBe("c".repeat(100));
  });

  it("finds nothing in another text", () => {
    expect(overlap("The p95 is high.", "All green.")).toBe(-1);
    expect(overlap("longer than the next", "short")).toBe(-1);
  });

  it("types only what is new after the store trimmed the text", () => {
    // As many lines as the store holds before it trims, all on screen.
    const line = `${"w".repeat(90)}\n`;
    let text = line.repeat(Math.floor(MAX_TEXT_CHARS / line.length));
    let state = start(text);
    const lastId = state.lines.at(-1)?.id;

    text = storeAppend(text, "y".repeat(80) + "\nthe new line");
    expect(text.length).toBe(MAX_TEXT_CHARS / 2);
    state = receive(state, text);

    expect(state.lines.at(-1)?.text).toBe("the new line");
    expect(state.lines.at(-2)?.text).toBe("y".repeat(80));
    expect(state.lines.at(-2)?.id).toBe((lastId ?? 0) + 1);
    expect(state.pending).toBe(80 + "the new line".length);
  });

  it("starts again, all on screen, from another text", () => {
    const before = ticks(receive(start(""), "Round 7 reasoning.\n"), 1);

    const state = receive(before, "Round 8.\nAll green.");

    expect(texts(state)).toEqual(["Round 8.", "All green."]);
    expect(state.pending).toBe(0);
    expect(shown(state)).toBe("Round 8.\nAll green.");
  });

  it("changes nothing for the same text", () => {
    const state = receive(start(""), "same");

    expect(receive(state, "same")).toBe(state);
  });

  it("shows at once what the store held already", () => {
    const state = start("Reading the history.\nBlue missed 2 network faults");

    expect(state.pending).toBe(0);
    expect(shown(state)).toBe(
      "Reading the history.\nBlue missed 2 network faults",
    );
  });
});

describe("reasoning: typing", () => {
  it("types a short delta a few characters per tick", () => {
    let state = receive(start(""), "All green.");
    expect(shown(state)).toBe("");
    expect(state.step).toBe(MIN_STEP);

    state = tick(state);
    expect(shown(state)).toBe("All");
    state = tick(state);
    expect(shown(state)).toBe("All gr");
    state = ticks(state, 2);
    expect(shown(state)).toBe("All green.");
    expect(state.pending).toBe(0);
    expect(state.step).toBe(0);
  });

  it("moves to the next line when the current one is typed", () => {
    let state = receive(start(""), "One.\nTwo.\n");

    state = tick(state);
    expect(state.cursor).toBe(0);
    state = tick(state);
    expect(state.cursor).toBe(1);
    expect(shown(state)).toBe("One.\nTw");
  });

  it("speeds up so that a long delta is typed within the lag bound", () => {
    const text = "z".repeat(5000);

    let state = receive(start(""), text);
    expect(state.step).toBe(5000 / LAG_TICKS);

    state = ticks(state, LAG_TICKS - 1);
    expect(state.pending).toBeGreaterThan(0);
    state = tick(state);
    expect(state.pending).toBe(0);
  });

  it("never falls behind the stream by more than the lag bound", () => {
    // A stream of uneven deltas, one per tick, as the store would apply.
    let seed = 7;
    const random = () => {
      seed = (seed * 48271) % 2147483647;
      return seed / 2147483647;
    };
    let text = "";
    let state = start("");
    const receivedAt: number[] = [];
    let behind = 0;

    for (let now = 0; now < 300; now += 1) {
      if (random() < 0.6) {
        const length = Math.floor(random() ** 3 * 400);
        text += Array.from({ length }, () =>
          random() < 0.005 ? "\n" : "a",
        ).join("");
      }
      // As in the feed: what the store holds is received, then one tick.
      state = tick(receive(state, text));
      receivedAt.push(text.length);

      // Everything received LAG_TICKS ticks ago, this one included, is on
      // screen. The lines are few enough here to all be kept.
      const due = receivedAt[now - LAG_TICKS + 1] ?? 0;
      const onScreen = shown(state).length;
      const dueOnScreen = text
        .slice(0, due)
        .split("\n")
        .filter((line) => line !== "")
        .join("\n").length;
      expect(onScreen).toBeGreaterThanOrEqual(dueOnScreen);
      behind += state.pending > 0 ? 1 : 0;
    }
    // The text was typed, not shown at once, and the lines were all kept.
    expect(behind).toBeGreaterThan(50);
    expect(state.lines.length).toBeLessThan(MAX_LINES);
  });

  it("does nothing once everything is typed", () => {
    const state = start("done");

    expect(tick(state)).toBe(state);
    expect(revealAll(state)).toBe(state);
  });

  it("shows everything at once on demand", () => {
    const state = revealAll(receive(start(""), "One.\nTwo, still open"));

    expect(shown(state)).toBe("One.\nTwo, still open");
    expect(state.pending).toBe(0);
    expect(state.step).toBe(0);
  });

  it("cuts the typed part of a line between whole characters", () => {
    expect(sliceWhole("a😀b", 2)).toBe("a😀");
    expect(sliceWhole("a😀b", 1)).toBe("a");
    expect(sliceWhole("a😀b", 3)).toBe("a😀");
    expect(sliceWhole("abc", 0)).toBe("");
    expect(sliceWhole("abc", 5)).toBe("abc");
  });
});
