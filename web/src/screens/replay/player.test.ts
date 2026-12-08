import { describe, expect, it } from "vitest";
import {
  currentIndex,
  parseStepParam,
  selectStep,
  startAt,
  stepForKey,
  tick,
  togglePlay,
} from "./player.ts";

const KEYS = ["a", "b", "c", "d"];

describe("parseStepParam", () => {
  it("reads a step number counted from 1", () => {
    expect(parseStepParam("1")).toBe(1);
    expect(parseStepParam("12")).toBe(12);
  });

  it.each([null, "", "0", "-1", "1.5", "2e1", " 3", "abc", "1234567"])(
    "ignores %j",
    (value) => {
      expect(parseStepParam(value)).toBeNull();
    },
  );
});

describe("startAt", () => {
  it("opens paused on the first step without a position", () => {
    expect(startAt(KEYS, null)).toEqual({ key: "a", index: 0, playing: false });
  });

  it("opens on the step of the URL, the last one if there are fewer", () => {
    expect(startAt(KEYS, 3)).toMatchObject({ key: "c", index: 2 });
    expect(startAt(KEYS, 99)).toMatchObject({ key: "d", index: 3 });
  });

  it("holds nothing while the log has no step", () => {
    expect(startAt([], 2)).toEqual({ key: null, index: 0, playing: false });
  });
});

describe("currentIndex", () => {
  it("follows the step on screen when steps are added before it", () => {
    const state = startAt(["b", "c"], 2);

    expect(currentIndex(state, ["a", "b", "c", "d"])).toBe(2);
  });

  it("keeps the position when the step is gone", () => {
    const state = startAt(KEYS, 3);

    expect(currentIndex(state, ["x", "y", "z", "w"])).toBe(2);
    expect(currentIndex(state, ["x"])).toBe(0);
  });
});

describe("selectStep", () => {
  it("puts a step on screen, within the steps there are", () => {
    const state = startAt(KEYS, null);

    expect(selectStep(state, KEYS, 2)).toMatchObject({ key: "c", index: 2 });
    expect(selectStep(state, KEYS, 9)).toMatchObject({ key: "d", index: 3 });
    expect(selectStep(state, KEYS, -1)).toMatchObject({ key: "a", index: 0 });
  });

  it("keeps playing", () => {
    const playing = { ...startAt(KEYS, null), playing: true };

    expect(selectStep(playing, KEYS, 2).playing).toBe(true);
  });
});

describe("togglePlay", () => {
  it("plays from the step on screen, and pauses", () => {
    const playing = togglePlay(startAt(KEYS, 2), KEYS);

    expect(playing).toMatchObject({ key: "b", playing: true });
    expect(togglePlay(playing, KEYS)).toMatchObject({
      key: "b",
      playing: false,
    });
  });

  it("starts over from the first step when played from the last", () => {
    expect(togglePlay(startAt(KEYS, 4), KEYS)).toMatchObject({
      key: "a",
      index: 0,
      playing: true,
    });
  });

  it("does nothing without a step", () => {
    const empty = startAt([], null);

    expect(togglePlay(empty, [])).toBe(empty);
  });
});

describe("tick", () => {
  it("moves to the next step and stops on the last one", () => {
    let state = togglePlay(startAt(KEYS, null), KEYS);

    state = tick(state, KEYS);
    expect(state).toMatchObject({ key: "b", playing: true });
    state = tick(state, KEYS);
    expect(state).toMatchObject({ key: "c", playing: true });
    state = tick(state, KEYS);
    expect(state).toMatchObject({ key: "d", playing: false });
  });

  it("stops on the last step when it is already there", () => {
    const state = { ...startAt(KEYS, 4), playing: true };

    expect(tick(state, KEYS)).toMatchObject({ key: "d", playing: false });
  });

  it("goes on from where the step on screen moved", () => {
    const state = { ...startAt(["b", "c"], 1), playing: true };

    expect(tick(state, ["a", "b", "c"])).toMatchObject({ key: "c" });
  });
});

describe("stepForKey", () => {
  it.each([
    ["ArrowRight", 1, 2],
    ["ArrowRight", 3, 3],
    ["ArrowLeft", 1, 0],
    ["ArrowLeft", 0, 0],
    ["Home", 2, 0],
    ["End", 0, 3],
  ])("%s from step %i goes to step %i", (key, from, to) => {
    expect(stepForKey(key, from, KEYS.length)).toBe(to);
  });

  it.each(["ArrowUp", "ArrowDown", " ", "Enter", "a", "PageDown"])(
    "leaves %j to the browser",
    (key) => {
      expect(stepForKey(key, 1, KEYS.length)).toBeNull();
    },
  );
});
