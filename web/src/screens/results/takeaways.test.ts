import { describe, expect, it } from "vitest";
import type { DefenceStats, FaultKind } from "../../types/index.ts";
import {
  IDS,
  SAMPLE_AI,
  SAMPLE_LOST_ROUND,
  SAMPLE_RUNBOOK,
  matchup,
  players,
  results,
  round,
  roundId,
  sampleResults,
  stats,
} from "./fixtures.ts";
import { faultRows, matchupTabs, type MatchupTab } from "./matchups.ts";
import { latestLostRound, takeawaysOf } from "./takeaways.ts";

type ByFault = Partial<Record<FaultKind, DefenceStats>>;

function tabOf(tabs: MatchupTab[], id: string): MatchupTab {
  const tab = tabs.find((candidate) => candidate.id === id);
  if (tab === undefined) {
    throw new Error(`no tab for ${id}`);
  }
  return tab;
}

/** The takeaways of the Blue AI vs runbook tab of a series of two. */
function defence(ai: ByFault, runbook: ByFault) {
  const tabs = matchupTabs(
    results(IDS.ai, [
      matchup({
        id: IDS.ai,
        red: players.redAi,
        blue: players.blueAi,
        byFault: ai,
      }),
      matchup({
        id: IDS.runbook,
        red: players.redAi,
        blue: players.runbook,
        byFault: runbook,
      }),
    ]),
  );
  const tab = tabOf(tabs, IDS.runbook);
  return takeawaysOf(tab, faultRows(tab));
}

/** The takeaways of the Red AI vs random tab of a series of two. */
function attack(ai: ByFault, random: ByFault) {
  const tabs = matchupTabs(
    results(IDS.random, [
      matchup({
        id: IDS.ai,
        red: players.redAi,
        blue: players.blueAi,
        byFault: ai,
      }),
      matchup({
        id: IDS.random,
        red: players.random,
        blue: players.blueAi,
        byFault: random,
      }),
    ]),
  );
  const tab = tabOf(tabs, IDS.random);
  return takeawaysOf(tab, faultRows(tab));
}

/** The takeaways of a matchup alone. */
function single(byFault: ByFault) {
  const [tab] = matchupTabs(
    results(IDS.ai, [
      matchup({
        id: IDS.ai,
        red: players.redAi,
        blue: players.blueAi,
        byFault,
      }),
    ]),
  );
  if (tab === undefined) {
    throw new Error("one tab");
  }
  return takeawaysOf(tab, faultRows(tab));
}

describe("takeaways of Blue AI vs runbook", () => {
  it("name the largest lead of each side, with its numbers", () => {
    expect(
      defence(
        {
          pod_kill: stats(9, 10),
          network_latency: stats(4, 5),
          packet_loss: stats(3, 4),
          bad_config: stats(1, 4),
          cpu_stress: stats(2, 2),
          memory_stress: stats(3, 3),
          http_error: stats(1, 1),
          scale_to_zero: stats(2, 2),
        },
        {
          pod_kill: stats(10, 10),
          network_latency: stats(0, 5),
          packet_loss: stats(1, 4),
          bad_config: stats(4, 4),
          cpu_stress: stats(2, 2),
          memory_stress: stats(3, 3),
        },
      ),
    ).toEqual([
      {
        tone: "blue",
        text: "Blue AI's largest lead: Network latency, 4 of 5 resolved against 0 of 5 for the runbook.",
      },
      {
        tone: "muted",
        text: "The runbook's largest lead: Bad configuration, 4 of 4 resolved against 1 of 4 for Blue AI.",
      },
      {
        tone: "muted",
        text: "2 fault types are tied. 2 fault types were not played in both matchups.",
      },
    ]);
  });

  it("break a tie on the gap by the number of rounds, then by the catalogue", () => {
    // Both gaps are 1/2: packet loss was played more often.
    expect(
      defence(
        { network_latency: stats(1, 2), packet_loss: stats(2, 4) },
        { network_latency: stats(0, 2), packet_loss: stats(0, 4) },
      )[0]?.text,
    ).toContain("Packet loss, 2 of 4");
    // Same gap, same rounds: the first in the catalogue.
    expect(
      defence(
        { http_error: stats(1, 1), network_latency: stats(1, 1) },
        { http_error: stats(0, 1), network_latency: stats(0, 1) },
      )[0]?.text,
    ).toContain("Network latency");
  });

  it("say so when a side is ahead nowhere", () => {
    expect(
      defence({ pod_kill: stats(3, 4) }, { pod_kill: stats(3, 4) }),
    ).toEqual([
      {
        tone: "muted",
        text: "Blue AI is ahead of the runbook on no fault type.",
      },
      {
        tone: "muted",
        text: "The runbook is ahead of Blue AI on no fault type.",
      },
      {
        tone: "muted",
        text: "1 fault type is tied. 7 fault types were not played in both matchups.",
      },
    ]);
  });

  it("say nothing can be compared before a kind is played by both", () => {
    expect(defence({ pod_kill: stats(1, 1) }, {})).toEqual([
      {
        tone: "muted",
        text: "No fault type was played in both matchups yet.",
      },
    ]);
  });

  it("read the sample series", () => {
    const tabs = matchupTabs(sampleResults);
    const tab = tabOf(tabs, SAMPLE_RUNBOOK);

    expect(takeawaysOf(tab, faultRows(tab)).map((item) => item.text)).toEqual([
      "Blue AI's largest lead: Pod killed, 1 of 1 resolved against 1 of 2 for the runbook.",
      "The runbook is ahead of Blue AI on no fault type.",
      "7 fault types were not played in both matchups.",
    ]);
  });
});

describe("takeaways of Red AI vs random", () => {
  it("give Red AI's lead in red and random Red's in a muted dot", () => {
    expect(
      attack(
        { network_latency: stats(1, 4), pod_kill: stats(5, 5) },
        { network_latency: stats(4, 4), pod_kill: stats(3, 5) },
      ),
    ).toEqual([
      {
        tone: "red",
        text: "Red AI's largest lead: Network latency, Blue resolved 1 of 4 against it and 4 of 4 against random Red.",
      },
      {
        tone: "muted",
        text: "Random Red's largest lead: Pod killed, Blue resolved 3 of 5 against it and 5 of 5 against Red AI.",
      },
      {
        tone: "muted",
        text: "6 fault types were not played in both matchups.",
      },
    ]);
  });

  it("say so when a side does more damage nowhere", () => {
    expect(
      attack({ pod_kill: stats(5, 5) }, { pod_kill: stats(4, 5) }).map(
        (item) => item.text,
      ),
    ).toEqual([
      "Red AI does more damage than random Red on no fault type.",
      "Random Red's largest lead: Pod killed, Blue resolved 4 of 5 against it and 5 of 5 against Red AI.",
      "7 fault types were not played in both matchups.",
    ]);
  });
});

describe("takeaways of a matchup alone", () => {
  it("name the highest and the lowest resolution rates", () => {
    expect(
      single({
        pod_kill: stats(5, 5),
        packet_loss: stats(1, 4),
        bad_config: stats(2, 2),
        network_latency: stats(1, 2),
      }),
    ).toEqual([
      {
        tone: "blue",
        text: "Blue's best result: Pod killed, 5 of 5 resolved.",
      },
      {
        tone: "red",
        text: "Blue's weakest result: Packet loss, 1 of 4 resolved.",
      },
      { tone: "muted", text: "4 fault types were not played." },
    ]);
  });

  it("break ties on the rate by the number of rounds", () => {
    // Network latency (0 of 1) and packet loss (0 of 4) are both the
    // lowest: packet loss was played more often.
    expect(
      single({
        network_latency: stats(0, 1),
        packet_loss: stats(0, 4),
        pod_kill: stats(1, 1),
      })[1]?.text,
    ).toBe("Blue's weakest result: Packet loss, 0 of 4 resolved.");
  });

  it("have no weakest result when every rate is the same", () => {
    expect(
      single({ pod_kill: stats(2, 2), bad_config: stats(3, 3) }).map(
        (item) => item.tone,
      ),
    ).toEqual(["blue", "muted"]);
  });

  it("wait for a counted round", () => {
    expect(single({})).toEqual([
      { tone: "muted", text: "No finished round to read yet." },
    ]);
  });
});

describe("latestLostRound", () => {
  it("is the latest finished round won by Red", () => {
    const tournament = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      status: "running",
      rounds: [
        round(IDS.ai, 1, "red"),
        round(IDS.ai, 2, "red"),
        round(IDS.ai, 3, "blue"),
        round(IDS.ai, 4, "none"),
        round(IDS.ai, 5, "playing"),
      ],
    });

    expect(latestLostRound(tournament)?.round.id).toBe(roundId(IDS.ai, 2));
  });

  it("is the lost round of the sample", () => {
    const ai = sampleResults.matchups.find(
      (candidate) => candidate.tournament.id === SAMPLE_AI,
    );

    expect(ai && latestLostRound(ai)?.round.id).toBe(SAMPLE_LOST_ROUND);
  });

  it("does not exist while Blue has lost nothing", () => {
    const tournament = matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      rounds: [round(IDS.ai, 1, "blue"), round(IDS.ai, 2, "playing")],
    });

    expect(latestLostRound(tournament)).toBeNull();
  });
});
