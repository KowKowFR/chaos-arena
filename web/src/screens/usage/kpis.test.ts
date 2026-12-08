import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type { UsageReport } from "../../types/index.ts";
import { costLine, perWinLine, periodLine } from "./kpis.ts";

const [roundReport, tournamentReport, monthReport] =
  samples.UsageReport as UsageReport[];

describe("periodLine", () => {
  it("says which round, and whether it is still played", () => {
    expect(periodLine(roundReport)).toBe("Round 03 · in progress");

    const [summary] = roundReport.rounds;
    const over: UsageReport = {
      ...roundReport,
      rounds: [{ ...summary, round: { ...summary.round, phase: "finished" } }],
    };
    expect(periodLine(over)).toBe("Round 03 · finished");
    expect(periodLine({ ...roundReport, rounds: [] })).toBe(
      "No round played yet",
    );
  });

  it("counts the rounds of the tournament and says where it stands", () => {
    expect(periodLine(tournamentReport)).toBe("3 of 20 rounds · in progress");

    const tournament = tournamentReport.tournament;
    if (tournament === null) {
      throw new Error("the sample has a tournament");
    }
    const finished: UsageReport = {
      ...tournamentReport,
      tournament: { ...tournament, status: "finished" },
    };
    expect(periodLine(finished)).toBe("3 of 20 rounds · finished");
    expect(periodLine({ ...tournamentReport, tournament: null })).toBe(
      "No tournament played yet",
    );
  });

  it("counts the tournaments and rounds of the month", () => {
    expect(periodLine(monthReport)).toBe("0 tournaments · 0 rounds");
    expect(
      periodLine({ ...monthReport, tournament_count: 1, round_count: 1 }),
    ).toBe("1 tournament · 1 round");
  });
});

describe("costLine", () => {
  it("splits the cost between the sides", () => {
    expect(costLine(tournamentReport)).toBe("Red $0.05 · Blue $0.22");
    expect(costLine(monthReport)).toBe("No model call yet");
  });
});

describe("perWinLine", () => {
  it("says when no round was resolved", () => {
    expect(perWinLine(tournamentReport)).toBe("Blue, average over the period");
    expect(perWinLine(roundReport)).toBe("No round resolved yet");
  });
});
