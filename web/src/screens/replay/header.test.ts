import { describe, expect, it } from "vitest";
import type { RoundOutcome, Side } from "../../types/index.ts";
import { LOST, RUNNING, endedLog, logOf } from "./fixtures.ts";
import { isRunning, replayHeader } from "./header.ts";

describe("replayHeader", () => {
  it("describes the sample round, lost by Blue", () => {
    expect(replayHeader(LOST.summary)).toEqual({
      eyebrow: "Replay · Manche 02",
      heading: "Pourquoi Blue a perdu cette manche",
      winner: { label: "Gagnée par Red", tone: "red" },
      fault: "Perte de paquets · notifier",
      running: false,
    });
  });

  it("describes a round being played without giving its attack away", () => {
    expect(replayHeader(RUNNING.summary)).toEqual({
      eyebrow: "Replay · Manche 03",
      heading: "Cette manche est encore en cours",
      winner: { label: "En cours", tone: "neutral" },
      fault: "Panne masquée jusqu'à la fin",
      running: true,
    });
  });

  // One row per outcome of the contract, with the winner the referee gives it.
  it.each<[RoundOutcome, Side | null, string, string, string]>([
    [
      "recovered",
      "blue",
      "Comment Blue a gagné cette manche",
      "Gagnée par Blue",
      "Perte de paquets · notifier",
    ],
    [
      "open_timed_out",
      null,
      "Pourquoi cette manche n'a pas de vainqueur",
      "Sans vainqueur",
      "Aucune attaque appliquée",
    ],
    [
      "attack_timed_out",
      "blue",
      "Pourquoi Red a déclaré forfait sur cette manche",
      "Gagnée par Blue",
      "Aucune attaque appliquée",
    ],
    [
      "in_progress_timed_out",
      "red",
      "Pourquoi Blue a perdu cette manche",
      "Gagnée par Red",
      "Perte de paquets · notifier",
    ],
    [
      "recovering_timed_out",
      "red",
      "Pourquoi Blue a perdu cette manche",
      "Gagnée par Red",
      "Perte de paquets · notifier",
    ],
    [
      "stopped",
      null,
      "Cette manche a été arrêtée",
      "Sans vainqueur",
      "Perte de paquets · notifier",
    ],
  ])(
    "titles a round that ended %s",
    (outcome, winner, heading, pill, fault) => {
      const attack =
        outcome === "open_timed_out" || outcome === "attack_timed_out"
          ? null
          : LOST.summary.attack;

      const header = replayHeader(endedLog(outcome, winner, attack).summary);

      expect(header).toMatchObject({ heading, fault, running: false });
      expect(header.winner.label).toBe(pill);
    },
  );

  it("titles a round stopped before any attack without a fault", () => {
    const header = replayHeader(endedLog("stopped", null, null).summary);

    expect(header).toMatchObject({
      heading: "Cette manche a été arrêtée",
      winner: { label: "Sans vainqueur", tone: "neutral" },
      fault: "Aucune attaque appliquée",
    });
  });

  it("follows the winner, the referee's rule, when the outcome disagrees", () => {
    const summary = logOf({
      summary: { outcome: "recovered" },
      round: { winner: "red" },
    }).summary;

    expect(replayHeader(summary).heading).toBe(
      "Pourquoi Blue a perdu cette manche",
    );
  });

  it("colors the winner pill by side", () => {
    expect(
      replayHeader(endedLog("recovered", "blue").summary).winner.tone,
    ).toBe("blue");
    expect(
      replayHeader(endedLog("open_timed_out", null, null).summary).winner.tone,
    ).toBe("neutral");
  });

  it("names a fault it does not know from its own name", () => {
    const summary = logOf({
      summary: {
        attack: {
          kind: "disk_full" as never,
          target: "tasks",
          intensity: null,
          justification: "",
        },
      },
    }).summary;

    expect(replayHeader(summary).fault).toBe("disk full · tasks");
  });

  it("leaves the round number out when the log does not give one", () => {
    const summary = logOf({ round: { number: "two" as never } }).summary;

    expect(replayHeader(summary).eyebrow).toBe("Replay");
  });

  it("reads a summary without a round as a finished round with no winner", () => {
    const summary = { ...LOST.summary, round: undefined as never };

    expect(replayHeader(summary)).toMatchObject({
      eyebrow: "Replay",
      heading: "Pourquoi cette manche n'a pas de vainqueur",
      running: false,
    });
  });
});

describe("isRunning", () => {
  it("is true in every phase but finished, as the API layer polls", () => {
    for (const phase of [
      "open",
      "attack",
      "in_progress",
      "recovering",
    ] as const) {
      expect(isRunning(logOf({ round: { phase } }).summary)).toBe(true);
    }
    expect(isRunning(LOST.summary)).toBe(false);
  });
});
