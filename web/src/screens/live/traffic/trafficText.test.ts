import { describe, expect, it } from "vitest";
import { clock } from "../../../live/fixtures.ts";
import type { SloPoint } from "../../../live/index.ts";
import { trafficState, type TrafficState } from "./trafficState.ts";
import {
  announceTraffic,
  describeTraffic,
  formatDeltaMs,
  formatMs,
  formatPercent,
  trafficNote,
} from "./trafficText.ts";

type Values = {
  gateway?: number;
  tasks?: number;
  notifier?: number;
  errors?: number | null;
};

function point(second: number, values: Values = {}): SloPoint {
  const { errors = 0.002, ...latencies } = values;
  const at = clock(second);
  return {
    seq: second + 1,
    at,
    t: Date.parse(at),
    sample: {
      gateway_error_rate: errors,
      gateway_latency_p95_ms: null,
      service_latency_p95_ms: latencies,
    },
  };
}

const CALM = { gateway: 120, tasks: 98, notifier: 31 };
const calm = [point(0, CALM), point(2, CALM), point(4, CALM)];

/** The state after the calm and one more sample, taken after the attack. */
function after(values: Values): TrafficState {
  return trafficState([...calm, point(6, values)], Date.parse(clock(6)));
}

const EMPTY = trafficState([], Infinity);
const TOPOLOGY =
  "gateway appelle tasks ; tasks appelle notifier et PostgreSQL.";

describe("formats", () => {
  it("round milliseconds", () => {
    expect(formatMs(640)).toBe("640 ms");
    expect(formatMs(31.4)).toBe("31 ms");
    expect(formatMs(2499.6)).toBe("2500 ms");
  });

  it("sign a change of latency", () => {
    expect(formatDeltaMs(542)).toBe("+542 ms");
    expect(formatDeltaMs(-12.2)).toBe("−12 ms");
    expect(formatDeltaMs(0.2)).toBe("+0 ms");
  });

  it("write a ratio as a percentage with one decimal at most", () => {
    expect(formatPercent(0.002)).toBe("0,2 %");
    expect(formatPercent(0.041)).toBe("4,1 %");
    expect(formatPercent(0.3)).toBe("30 %");
    expect(formatPercent(1)).toBe("100 %");
    expect(formatPercent(0)).toBe("0 %");
  });
});

describe("trafficNote", () => {
  it("says why the map is empty", () => {
    expect(trafficNote(false, EMPTY, false)).toBe("noRound");
    expect(trafficNote(true, EMPTY, false)).toBe("noSample");
  });

  it("says that the reading is old before anything else about it", () => {
    expect(trafficNote(true, after(CALM), true)).toBe("stale");
  });

  it("explains the red once something is rated, and says when nothing is", () => {
    expect(trafficNote(true, after(CALM), false)).toBe("legend");
    expect(
      trafficNote(true, trafficState([point(0, CALM)], Infinity), false),
    ).toBe("noBaseline");
  });
});

describe("describeTraffic", () => {
  it("names the calls and says there is no round or no reading", () => {
    expect(describeTraffic(false, EMPTY, false, null)).toBe(
      `${TOPOLOGY} Aucune manche en cours.`,
    );
    expect(describeTraffic(true, EMPTY, false, null)).toBe(
      `${TOPOLOGY} Aucune mesure pour l'instant.`,
    );
  });

  it("gives each service with its p95 and its state", () => {
    expect(describeTraffic(true, after(CALM), false, null)).toBe(
      [
        TOPOLOGY,
        "gateway : p95 120 ms, normal.",
        "tasks : p95 98 ms, normal.",
        "notifier : p95 31 ms, normal.",
        "Taux d'erreur de la gateway : 0,2 %, normal.",
        "PostgreSQL n'a pas de métriques dans ce flux.",
      ].join(" "),
    );
  });

  it("says by how much a slow service is above its calm median", () => {
    const text = describeTraffic(
      true,
      after({ gateway: 660, tasks: 640, notifier: 31, errors: 0.041 }),
      false,
      null,
    );

    expect(text).toContain(
      "gateway : p95 660 ms, lent, 540 ms au-dessus de sa médiane au calme.",
    );
    expect(text).toContain(
      "tasks : p95 640 ms, lent, 542 ms au-dessus de sa médiane au calme.",
    );
    expect(text).toContain("notifier : p95 31 ms, normal.");
    expect(text).toContain(
      "Taux d'erreur de la gateway : 4,1 %, élevé, sa médiane au calme était de 0,2 %.",
    );
  });

  it("says which services are silent and which are not rated", () => {
    const silent = describeTraffic(
      true,
      after({ gateway: 4, errors: null }),
      false,
      null,
    );
    expect(silent).toContain("tasks : muet, il ne remonte aucune latence.");
    expect(silent).toContain("notifier : muet, il ne remonte aucune latence.");
    expect(silent).toContain("Taux d'erreur de la gateway : aucune valeur.");

    const unrated = describeTraffic(
      true,
      trafficState([point(0, CALM)], Infinity),
      false,
      null,
    );
    expect(unrated).toContain("tasks : p95 98 ms, non évalué.");
    expect(unrated).toContain(
      "Taux d'erreur de la gateway : 0,2 %, non évalué.",
    );
  });

  it("says first that a stale reading is the last one received", () => {
    expect(describeTraffic(true, after(CALM), true, null)).toContain(
      `${TOPOLOGY} Aucune nouvelle mesure depuis 10 secondes ; voici la dernière. gateway :`,
    );
  });

  it("names Red's target only when it is handed the revealed attack", () => {
    const state = after({ ...CALM, tasks: 640 });

    expect(describeTraffic(true, state, false, null)).not.toContain("Red");
    expect(
      describeTraffic(true, state, false, {
        kind: "network_latency",
        target: "tasks",
      }),
    ).toMatch(/Red a attaqué tasks : Latence réseau\.$/);
    expect(
      describeTraffic(true, state, false, {
        kind: "network_latency",
        target: "tasks",
        second: { kind: "http_error", target: "notifier", intensity: null },
      }),
    ).toMatch(
      /Red a attaqué tasks : Latence réseau\. Red a attaqué notifier : Réponses en erreur\.$/,
    );
  });
});

describe("announceTraffic", () => {
  it("is empty before the first sample", () => {
    expect(announceTraffic(EMPTY)).toBe("");
  });

  it("gives the state of each series, without numbers", () => {
    expect(
      announceTraffic(after({ gateway: 660, tasks: 640, errors: 0.3 })),
    ).toBe(
      "gateway : lent. tasks : lent. notifier : muet. Erreurs de la gateway : élevé.",
    );
  });

  it("does not change while the numbers move inside the same states", () => {
    const first = announceTraffic(after({ ...CALM, tasks: 640 }));
    const second = announceTraffic(
      after({ ...CALM, tasks: 655, gateway: 131 }),
    );

    expect(first).toBe(
      "gateway : normal. tasks : lent. notifier : normal. Erreurs de la gateway : normal.",
    );
    expect(second).toBe(first);
  });
});
