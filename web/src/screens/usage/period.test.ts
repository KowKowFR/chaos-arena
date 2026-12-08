import { describe, expect, it } from "vitest";
import { apiPaths } from "../../api/index.ts";
import { ROUND_7, TOURNAMENT, opened } from "../../live/fixtures.ts";
import { applyEvents, emptyLiveData } from "../../live/state.ts";
import { initialLiveState } from "../../live/store.ts";
import { samples } from "../../types/generated/samples.ts";
import type { UsageReport } from "../../types/index.ts";
import {
  DEFAULT_PERIOD,
  PERIODS,
  reportSubject,
  selectLiveTournamentId,
  usageScope,
} from "./period.ts";

const [roundReport, tournamentReport, monthReport] =
  samples.UsageReport as UsageReport[];

describe("periods", () => {
  it("are the round, the tournament and the month, the tournament first shown", () => {
    expect(PERIODS).toEqual(["round", "tournament", "month"]);
    expect(DEFAULT_PERIOD).toBe("tournament");
  });
});

describe("usageScope", () => {
  it("asks for the round and the tournament the live store knows", () => {
    expect(apiPaths.usage(usageScope("round", ROUND_7, TOURNAMENT))).toBe(
      `/api/usage?period=round&round_id=${ROUND_7}`,
    );
    expect(apiPaths.usage(usageScope("tournament", ROUND_7, TOURNAMENT))).toBe(
      `/api/usage?period=tournament&tournament_id=${TOURNAMENT}`,
    );
  });

  it("asks for the referee's latest when the store knows none", () => {
    expect(apiPaths.usage(usageScope("round", null, null))).toBe(
      "/api/usage?period=round",
    );
    expect(apiPaths.usage(usageScope("tournament", null, null))).toBe(
      "/api/usage?period=tournament",
    );
  });

  it("never sends an id with the month", () => {
    expect(apiPaths.usage(usageScope("month", ROUND_7, TOURNAMENT))).toBe(
      "/api/usage?period=month",
    );
  });
});

describe("selectLiveTournamentId", () => {
  it("reads the tournament of the latest round the stream named", () => {
    const state = {
      ...initialLiveState(),
      ...applyEvents(emptyLiveData(), [opened(1)]),
    };

    expect(selectLiveTournamentId(initialLiveState())).toBeNull();
    expect(selectLiveTournamentId(state)).toBe(TOURNAMENT);
  });
});

describe("reportSubject", () => {
  it("names the round, the tournament or the month of a report", () => {
    expect(reportSubject(roundReport)).toBe(
      `round:${roundReport.rounds[0].round.id}`,
    );
    expect(reportSubject(tournamentReport)).toBe(
      `tournament:${tournamentReport.tournament?.id}`,
    );
    expect(reportSubject(monthReport)).toBe("month:2026-12-01T00:00:00Z");
  });

  it("does not change with the numbers of the same subject", () => {
    const later: UsageReport = {
      ...tournamentReport,
      last_seq: 400,
      round_count: 4,
    };

    expect(reportSubject(later)).toBe(reportSubject(tournamentReport));
  });

  it("tells reports without a round or a tournament apart from the others", () => {
    expect(reportSubject({ ...roundReport, rounds: [] })).toBe("round:none");
    expect(reportSubject({ ...tournamentReport, tournament: null })).toBe(
      "tournament:none",
    );
  });
});
