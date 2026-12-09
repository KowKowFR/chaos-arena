import { describe, expect, it } from "vitest";
import type { DiagnosisLive, SloPoint } from "../../../live/index.ts";
import type { DiagnosisOutcome } from "../../../types/index.ts";
import {
  clockTime,
  describeChart,
  markerSentence,
  roundMarkers,
  trendOf,
  type ChartFacts,
} from "./summary.ts";

const ORIGIN = Date.UTC(2026, 11, 7, 14, 45, 0);
const at = (second: number) => new Date(ORIGIN + second * 1000).toISOString();

function sample(second: number, p95: number | null): SloPoint {
  return {
    seq: second + 1,
    at: at(second),
    t: ORIGIN + second * 1000,
    sample: {
      gateway_error_rate: null,
      gateway_latency_p95_ms: p95,
      service_latency_p95_ms: {},
    },
  };
}

/** One sample every 2 s from the start of the round. */
const series = (...values: (number | null)[]) =>
  values.map((value, index) => sample(index * 2, value));

function diagnosis(
  second: number,
  outcome: DiagnosisOutcome,
  attempt: number,
): DiagnosisLive {
  return {
    seq: 1000 + second,
    at: at(second),
    callId: `call-${second}`,
    graded: {
      diagnosis: { service: "tasks", kind: "network_latency" },
      outcome,
      attempt,
      attempts_left: 3 - attempt,
    },
  };
}

describe("trendOf", () => {
  it("has nothing to say about a single sample, or none", () => {
    expect(trendOf([])).toBeNull();
    expect(trendOf(series(120))).toBeNull();
  });

  it("is steady while the value moves by less than a fifth", () => {
    expect(trendOf(series(120, 124, 128, 118))).toEqual({
      direction: "steady",
      fromMs: 120,
      overMs: 6000,
    });
    expect(trendOf(series(100, 119))?.direction).toBe("steady");
    expect(trendOf(series(119, 100))?.direction).toBe("steady");
  });

  it("rises and falls from a fifth up or down", () => {
    expect(trendOf(series(100, 120))?.direction).toBe("rising");
    expect(trendOf(series(120, 100))?.direction).toBe("falling");
  });

  it("compares with the value read thirty seconds earlier, not the first one", () => {
    // 20 samples at 640 ms after a calm start: 40 s of plateau.
    const plateau = series(120, ...Array.from({ length: 20 }, () => 640));

    expect(trendOf(plateau)).toEqual({
      direction: "steady",
      fromMs: 640,
      overMs: 30_000,
    });
  });

  it("compares with the oldest value while the series is shorter than that", () => {
    expect(trendOf(series(120, 300, 640))).toEqual({
      direction: "rising",
      fromMs: 120,
      overMs: 4000,
    });
  });

  it("skips the samples without a value when it looks back", () => {
    expect(trendOf(series(120, null, null, 640))).toEqual({
      direction: "rising",
      fromMs: 120,
      overMs: 6000,
    });
  });

  it("says nothing when the latest sample has no value", () => {
    expect(trendOf(series(120, 640, null))).toBeNull();
  });
});

describe("roundMarkers", () => {
  it("places the attack and each diagnosis on the round clock, oldest first", () => {
    const markers = roundMarkers(ORIGIN, at(8), [
      diagnosis(30, "partial", 1),
      diagnosis(56, "correct", 2),
    ]);

    expect(markers).toEqual([
      { key: "attack", kind: "attack", elapsedMs: 8000 },
      {
        key: "1030",
        kind: "diagnosis",
        elapsedMs: 30_000,
        outcome: "partial",
        attempt: 1,
      },
      {
        key: "1056",
        kind: "diagnosis",
        elapsedMs: 56_000,
        outcome: "correct",
        attempt: 2,
      },
    ]);
  });

  it("has no marker before anything happened", () => {
    expect(roundMarkers(ORIGIN, null, [])).toEqual([]);
  });

  it("says each marker in a sentence", () => {
    const [attack, wrong] = roundMarkers(ORIGIN, at(8), [
      diagnosis(75, "wrong", 1),
    ]);

    expect(markerSentence(attack)).toBe("Attaque appliquée à 00:08.");
    expect(markerSentence(wrong)).toBe("Diagnostic 1 à 01:15 : faux.");
  });
});

describe("clockTime", () => {
  it("reads a time on the round clock as mm:ss", () => {
    expect(clockTime(0)).toBe("00:00");
    expect(clockTime(8999)).toBe("00:08");
    expect(clockTime(300_000)).toBe("05:00");
    expect(clockTime(-10)).toBe("00:00");
  });
});

describe("describeChart", () => {
  const facts = (changes: Partial<ChartFacts> = {}): ChartFacts => ({
    hasRound: true,
    originMs: ORIGIN,
    points: [],
    markers: [],
    over: false,
    stale: false,
    ...changes,
  });

  it("says there is no round", () => {
    expect(describeChart(facts({ hasRound: false, originMs: null }))).toBe(
      "Aucune manche en cours.",
    );
  });

  it("says no sample was received yet", () => {
    expect(describeChart(facts())).toBe(
      "Aucune mesure de latence reçue pour l'instant. Pas encore d'attaque. Pas encore de diagnostic.",
    );
  });

  it("gives the latest value alone when there is nothing to compare it with", () => {
    expect(describeChart(facts({ points: series(120) }))).toBe(
      "Dernier p95 : 120 ms. Pas encore d'attaque. Pas encore de diagnostic. Échelle logarithmique de 1 ms à 10 s.",
    );
  });

  it("gives the latest value, its trend, and when the attack and the diagnoses happened", () => {
    const description = describeChart(
      facts({
        points: series(120, 124, 300, 660),
        markers: roundMarkers(ORIGIN, at(3), [
          diagnosis(30, "partial", 1),
          diagnosis(56, "correct", 2),
        ]),
      }),
    );

    expect(description).toBe(
      "Dernier p95 : 660 ms, en hausse par rapport aux 120 ms d'il y a 6 s. " +
        "Attaque appliquée à 00:03. " +
        "Diagnostic 1 à 00:30 : partiel. Diagnostic 2 à 00:56 : correct. " +
        "Échelle logarithmique de 1 ms à 10 s.",
    );
  });

  it("says a value is steady, and falling when it comes back down", () => {
    expect(describeChart(facts({ points: series(120, 124) }))).toContain(
      "Dernier p95 : 124 ms, stable depuis 2 s.",
    );
    expect(describeChart(facts({ points: series(640, 300, 118) }))).toContain(
      "Dernier p95 : 118 ms, en baisse par rapport aux 640 ms d'il y a 4 s.",
    );
  });

  it("says the gateway reports nothing, and what it last reported", () => {
    expect(
      describeChart(facts({ points: series(120, 640, null, null) })),
    ).toContain(
      "La dernière mesure n'a pas de valeur : la gateway n'en a remonté aucune. Dernière valeur : 640 ms à 00:02.",
    );
  });

  it("compares with the threshold only when it is given one", () => {
    const points = series(120, 660);

    expect(describeChart(facts({ points }))).not.toContain("threshold");
    expect(describeChart(facts({ points, thresholdMs: 300 }))).toContain(
      "Au-dessus du seuil SLO de 300 ms.",
    );
    expect(
      describeChart(facts({ points: series(660, 120), thresholdMs: 300 })),
    ).toContain("Sous le seuil SLO de 300 ms.");
  });

  it("says when the round is over and when the connection is lost", () => {
    const points = series(120);

    expect(describeChart(facts({ points, over: true }))).toContain(
      "La manche est terminée.",
    );
    expect(describeChart(facts({ points, stale: true }))).toContain(
      "Pas de connexion à l'arbitre : voici le dernier état reçu.",
    );
  });
});
