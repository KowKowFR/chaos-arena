import { describe, expect, it } from "vitest";
import {
  ROUND_7,
  ROUND_8,
  TOURNAMENT,
  finished,
  opened,
  score,
  text,
} from "../../../live/fixtures.ts";
import { ingest } from "../../../live/index.ts";
import { createLiveStore } from "../../../live/store.ts";
import {
  createRoundSummariesSelector,
  roundCells,
  roundsWon,
  type RoundSummary,
} from "./roundsStrip.ts";

function summary(
  number: number | null,
  result: "red" | "blue" | "none" | "playing",
  tournamentId = TOURNAMENT,
): RoundSummary {
  return {
    id: `${tournamentId}-round-${number}`,
    tournamentId,
    number,
    winner: result === "red" || result === "blue" ? result : null,
    finished: result !== "playing",
    attackMs: null,
    defenceMs: null,
  };
}

const statesOf = (cells: ReturnType<typeof roundCells>) =>
  cells.map((cell) => cell.state);

describe("roundCells", () => {
  it("has no cell while the store holds no round", () => {
    expect(roundCells([])).toEqual([]);
  });

  it("has one cell per round, from round 1 to the current one", () => {
    const cells = roundCells([
      summary(1, "blue"),
      summary(2, "red"),
      summary(3, "playing"),
    ]);

    expect(cells).toEqual([
      { number: 1, state: "blue" },
      { number: 2, state: "red" },
      { number: 3, state: "playing" },
    ]);
  });

  it("outlines the rounds played before the ones the store holds", () => {
    // The store keeps five rounds: round 7 is on, rounds 1 and 2 are gone.
    const cells = roundCells([
      summary(3, "blue"),
      summary(4, "blue"),
      summary(5, "red"),
      summary(6, "blue"),
      summary(7, "playing"),
    ]);

    expect(statesOf(cells)).toEqual([
      "unknown",
      "unknown",
      "blue",
      "blue",
      "red",
      "blue",
      "playing",
    ]);
  });

  it("colors the current round by its winner once it is finished", () => {
    expect(statesOf(roundCells([summary(1, "red")]))).toEqual(["red"]);
  });

  it("tells a finished round without a winner from the others", () => {
    expect(
      statesOf(roundCells([summary(1, "none"), summary(2, "playing")])),
    ).toEqual(["no_winner", "playing"]);
  });

  it("does not show as playing a round whose end was never received", () => {
    expect(
      statesOf(roundCells([summary(1, "playing"), summary(2, "playing")])),
    ).toEqual(["unknown", "playing"]);
  });

  it("leaves out a round whose number was not received", () => {
    expect(roundCells([summary(null, "playing")])).toEqual([]);
    expect(
      statesOf(roundCells([summary(1, "blue"), summary(null, "playing")])),
    ).toEqual(["blue"]);
  });

  it("starts again at round 1 with a new tournament", () => {
    // The store still holds the end of the previous tournament.
    const cells = roundCells([
      summary(19, "blue", "previous"),
      summary(20, "red", "previous"),
      summary(1, "blue"),
      summary(2, "playing"),
    ]);

    expect(cells).toEqual([
      { number: 1, state: "blue" },
      { number: 2, state: "playing" },
    ]);
  });

  it("adds the rounds still to play once the total is known", () => {
    const cells = roundCells([summary(1, "blue"), summary(2, "playing")], 5);

    expect(statesOf(cells)).toEqual([
      "blue",
      "playing",
      "upcoming",
      "upcoming",
      "upcoming",
    ]);
  });

  it("trusts the stream over a total that is too small", () => {
    expect(roundCells([summary(6, "playing")], 5)).toHaveLength(6);
  });
});

describe("roundsWon", () => {
  it("counts the rounds each side won", () => {
    const cells = roundCells([
      summary(1, "blue"),
      summary(2, "red"),
      summary(3, "blue"),
      summary(4, "none"),
      summary(5, "playing"),
    ]);

    expect(roundsWon(cells)).toEqual({ red: 1, blue: 2 });
  });

  it("gives no count when the result of a played round is missing", () => {
    const cells = roundCells([summary(3, "blue"), summary(4, "playing")]);

    expect(roundsWon(cells)).toBeNull();
  });

  it("gives no count before the first round", () => {
    expect(roundsWon([])).toBeNull();
  });
});

describe("createRoundSummariesSelector", () => {
  it("summarizes the rounds of the store, oldest first", () => {
    const store = createLiveStore();
    const select = createRoundSummariesSelector();

    ingest(store, [opened(1), finished(2), opened(3, ROUND_8, 8)]);

    expect(select(store.getState())).toEqual([
      {
        id: ROUND_7,
        tournamentId: TOURNAMENT,
        number: 7,
        winner: "red",
        finished: true,
        attackMs: null,
        defenceMs: null,
      },
      {
        id: ROUND_8,
        tournamentId: TOURNAMENT,
        number: 8,
        winner: null,
        finished: false,
        attackMs: null,
        defenceMs: null,
      },
    ]);
  });

  it("answers with the same array until a summary changes", () => {
    const store = createLiveStore();
    const select = createRoundSummariesSelector();
    ingest(store, [opened(1)]);
    const before = select(store.getState());

    ingest(store, [text(2, "blue", "The p95 "), score(3, 20, 500)]);
    expect(select(store.getState())).toBe(before);

    ingest(store, [finished(4)]);
    const after = select(store.getState());
    expect(after).not.toBe(before);
    expect(select(store.getState())).toBe(after);
  });
});

describe("times of a round in its cell", () => {
  it("carries Red's and Blue's times when they are known", () => {
    const timed = {
      ...summary(1, "red"),
      attackMs: 40_000,
      defenceMs: 300_000,
    };
    expect(roundCells([timed])).toEqual([
      {
        number: 1,
        state: "red",
        attackMs: 40_000,
        defenceMs: 300_000,
        winner: "red",
      },
    ]);
  });
});
