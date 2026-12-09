import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type { UsageReport } from "../../types/index.ts";
import { costLine, perWinLine, periodLine } from "./kpis.ts";

const [roundReport, tournamentReport, monthReport] =
  samples.UsageReport as UsageReport[];

describe("periodLine", () => {
  it("says which round, and whether it is still played", () => {
    expect(periodLine(roundReport)).toBe("Manche 03 · en cours");

    const [summary] = roundReport.rounds;
    const over: UsageReport = {
      ...roundReport,
      rounds: [{ ...summary, round: { ...summary.round, phase: "finished" } }],
    };
    expect(periodLine(over)).toBe("Manche 03 · terminé");
    expect(periodLine({ ...roundReport, rounds: [] })).toBe(
      "Aucune manche jouée pour l'instant",
    );
  });

  it("counts the rounds of the tournament and says where it stands", () => {
    expect(periodLine(tournamentReport)).toBe("3 manches sur 20 · en cours");

    const tournament = tournamentReport.tournament;
    if (tournament === null) {
      throw new Error("the sample has a tournament");
    }
    const finished: UsageReport = {
      ...tournamentReport,
      tournament: { ...tournament, status: "finished" },
    };
    expect(periodLine(finished)).toBe("3 manches sur 20 · terminé");
    expect(periodLine({ ...tournamentReport, tournament: null })).toBe(
      "Aucun tournoi joué pour l'instant",
    );
  });

  it("counts the tournaments and rounds of the month", () => {
    expect(periodLine(monthReport)).toBe("0 tournoi · 0 manche");
    expect(
      periodLine({ ...monthReport, tournament_count: 1, round_count: 1 }),
    ).toBe("1 tournoi · 1 manche");
  });
});

describe("costLine", () => {
  it("splits the cost between the sides", () => {
    expect(costLine(tournamentReport)).toBe(
      "Red 0,05\u00a0$ · Blue 0,22\u00a0$",
    );
    expect(costLine(monthReport)).toBe("Aucun appel de modèle pour l'instant");
  });
});

describe("perWinLine", () => {
  it("says when no round was resolved", () => {
    expect(perWinLine(tournamentReport)).toBe("Blue, moyenne sur la période");
    expect(perWinLine(roundReport)).toBe(
      "Aucune manche résolue pour l'instant",
    );
  });
});
