import { describe, expect, it } from "vitest";
import type { FaultKind } from "../../types/index.ts";
import { ALL_FAULTS, sampleResults, stats } from "./fixtures.ts";
import {
  advantage,
  catalogueOrder,
  compareGaps,
  compareRates,
  networkCounts,
  percentOf,
  rateOf,
  undetectedOf,
} from "./stats.ts";

describe("catalogueOrder", () => {
  it("follows the order of FaultKind", () => {
    const shuffled: FaultKind[] = [...ALL_FAULTS].reverse();

    expect(
      shuffled.sort((x, y) => catalogueOrder(x) - catalogueOrder(y)),
    ).toEqual(ALL_FAULTS);
  });

  it("puts a kind this build does not know after the others", () => {
    expect(catalogueOrder("disk_full" as FaultKind)).toBeGreaterThan(
      catalogueOrder("scale_to_zero"),
    );
  });
});

describe("rates", () => {
  it("divide the two counts", () => {
    expect(rateOf(19, 20)).toBe(0.95);
    expect(percentOf(19, 20)).toBe(95);
    expect(percentOf(2, 3)).toBe(67);
    expect(percentOf(1, 3)).toBe(33);
  });

  it("are zero when nothing was resolved, and absent without rounds", () => {
    expect(rateOf(0, 4)).toBe(0);
    expect(percentOf(0, 4)).toBe(0);
    expect(rateOf(0, 0)).toBeNull();
    expect(percentOf(0, 0)).toBeNull();
  });
});

describe("advantage (DefenceStats::compare_resolution)", () => {
  it("goes to the higher resolution rate", () => {
    expect(advantage(stats(14, 20), stats(3, 20))).toBe("subject");
    expect(advantage(stats(3, 20), stats(14, 20))).toBe("reference");
    expect(advantage(stats(20, 20), stats(20, 20))).toBe("tie");
  });

  it("compares rates exactly, not counts nor rounded percentages", () => {
    // 2 of 3 is a higher rate than 3 of 5; 1 of 2 ties with 5 of 10.
    expect(advantage(stats(2, 3), stats(3, 5))).toBe("subject");
    expect(advantage(stats(1, 2), stats(5, 10))).toBe("tie");
    // Both read 35% once rounded, but 6 of 17 is above 7 of 20.
    expect(percentOf(6, 17)).toBe(percentOf(7, 20));
    expect(advantage(stats(6, 17), stats(7, 20))).toBe("subject");
    expect(advantage(stats(7, 20), stats(6, 17))).toBe("reference");
  });

  it("does not exist without rounds on both sides", () => {
    expect(advantage(stats(0, 0), stats(3, 5))).toBeNull();
    expect(advantage(stats(3, 5), stats(0, 0))).toBeNull();
    expect(advantage(stats(0, 0), stats(0, 0))).toBeNull();
  });

  it("gives the advantages of the sample series", () => {
    const [runbook, ai] = sampleResults.matchups;
    if (runbook === undefined || ai === undefined) {
      throw new Error("the sample has two matchups");
    }

    expect(
      ai.by_fault.map((row, index) =>
        advantage(row.stats, runbook.by_fault[index]?.stats ?? stats(0, 0)),
      ),
    ).toEqual(["subject", null, null, null, null, null, null, null]);
    expect(advantage(ai.overall, runbook.overall)).toBe("tie");
  });
});

describe("networkCounts", () => {
  it("adds up the counts of latency, packet loss and error responses only", () => {
    const counts = networkCounts([
      { kind: "pod_kill", stats: stats(5, 5) },
      { kind: "network_latency", stats: stats(1, 3) },
      { kind: "packet_loss", stats: stats(0, 2) },
      { kind: "http_error", stats: stats(2, 2) },
      { kind: "bad_config", stats: stats(4, 4) },
    ]);

    expect(counts).toEqual({ resolved: 3, rounds: 7 });
  });

  it("is zero over zero without network faults", () => {
    expect(networkCounts([{ kind: "pod_kill", stats: stats(1, 2) }])).toEqual({
      resolved: 0,
      rounds: 0,
    });
  });
});

describe("undetectedOf", () => {
  it("counts the rounds without detection", () => {
    expect(undetectedOf(stats(3, 20, { detected: 16 }))).toBe(4);
    expect(undetectedOf(stats(0, 0))).toBe(0);
  });
});

describe("compareRates and compareGaps", () => {
  it("order rates exactly", () => {
    expect(compareRates(stats(1, 3), stats(2, 6))).toBe(0);
    expect(compareRates(stats(2, 3), stats(3, 5))).toBe(1);
    expect(compareRates(stats(0, 1), stats(1, 20))).toBe(-1);
  });

  it("order the gaps between two rates", () => {
    // 1/1 − 0/1 = 1 is larger than 3/4 − 1/4 = 1/2.
    const large = { a: stats(1, 1), b: stats(0, 1) };
    const small = { a: stats(3, 4), b: stats(1, 4) };

    expect(compareGaps(large, small)).toBe(1);
    expect(compareGaps(small, large)).toBe(-1);
    expect(
      compareGaps(
        { a: stats(2, 4), b: stats(0, 2) },
        { a: stats(1, 2), b: stats(0, 4) },
      ),
    ).toBe(0);
  });
});
