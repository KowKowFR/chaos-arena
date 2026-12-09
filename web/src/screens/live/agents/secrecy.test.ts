import { beforeEach, describe, expect, it } from "vitest";
import {
  ROUND_7,
  ROUND_8,
  event,
  finished,
  opened,
  text,
  usage,
} from "../../../live/fixtures.ts";
import { ingest, type LiveEvent } from "../../../live/index.ts";
import { createLiveStore, type LiveStore } from "../../../live/store.ts";
import type { Phase, Side } from "../../../types/index.ts";
import {
  selectHasSealedText,
  selectReasoningSealed,
  selectShownText,
} from "./secrecy.ts";

function phase(seq: number, name: Phase): LiveEvent {
  return event(seq, { type: "round.phase", data: { phase: name } });
}

let store: LiveStore;

/** The three answers for `side` in round 7, as the store stands. */
function read(side: Side) {
  const state = store.getState();
  return {
    sealed: selectReasoningSealed(ROUND_7, side)(state),
    shown: selectShownText(ROUND_7, side)(state),
    hidden: selectHasSealedText(ROUND_7, side)(state),
  };
}

beforeEach(() => {
  store = createLiveStore();
  ingest(store, [
    opened(1),
    text(2, "red", "Target: notifier."),
    text(3, "blue", "All green."),
  ]);
});

describe("Red's reasoning", () => {
  it.each<Phase>(["open", "attack", "in_progress", "recovering"])(
    "is sealed while the round is %s",
    (name) => {
      ingest(store, [phase(4, name)]);

      expect(read("red")).toEqual({ sealed: true, shown: "", hidden: true });
    },
  );

  it("is shown once the round is finished", () => {
    ingest(store, [finished(4)]);

    expect(read("red")).toEqual({
      sealed: false,
      shown: "Target: notifier.",
      hidden: false,
    });
  });

  it("is sealed in a round whose phase was not received", () => {
    // Joined during round 8: its opening, and so its phase, were missed.
    ingest(store, [text(4, "red", "Kill tasks.", { roundId: ROUND_8 })]);
    const state = store.getState();

    expect(selectReasoningSealed(ROUND_8, "red")(state)).toBe(true);
    expect(selectShownText(ROUND_8, "red")(state)).toBe("");
    expect(selectHasSealedText(ROUND_8, "red")(state)).toBe(true);
  });

  it("hides nothing before Red writes", () => {
    ingest(store, [opened(4, ROUND_8, 8)]);
    const state = store.getState();

    expect(selectReasoningSealed(ROUND_8, "red")(state)).toBe(true);
    expect(selectHasSealedText(ROUND_8, "red")(state)).toBe(false);
  });

  it("is masked from Red's first model call, while the referee holds its text", () => {
    ingest(store, [opened(4, ROUND_8, 8), usage(5, "red", ROUND_8)]);
    const state = store.getState();

    expect(selectHasSealedText(ROUND_8, "red")(state)).toBe(true);
    expect(selectShownText(ROUND_8, "red")(state)).toBe("");
  });

  it("is not masked once the round is finished, model calls or not", () => {
    ingest(store, [usage(4, "red"), finished(5)]);

    expect(read("red")).toEqual({
      sealed: false,
      shown: "Target: notifier.",
      hidden: false,
    });
  });

  it("has nothing to show without a round", () => {
    const state = createLiveStore().getState();

    expect(selectShownText(null, "red")(state)).toBe("");
    expect(selectHasSealedText(null, "red")(state)).toBe(false);
  });
});

describe("Blue's reasoning", () => {
  it.each<Phase>(["open", "attack", "in_progress", "recovering", "finished"])(
    "is never sealed (%s)",
    (name) => {
      ingest(store, [phase(4, name)]);

      expect(read("blue")).toEqual({
        sealed: false,
        shown: "All green.",
        hidden: false,
      });
    },
  );
});
