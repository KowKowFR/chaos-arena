import { describe, expect, it } from "vitest";
import { samples } from "../../types/generated/samples.ts";
import type { CreditBalance, CreditBudget } from "../../types/index.ts";
import { balanceView, budgetView } from "./budget.ts";

function budget(
  used: number,
  included: number | null,
  projected: number | null,
): CreditBudget {
  return {
    period_start: "2026-12-01T00:00:00Z",
    period_end: "2027-01-01T00:00:00Z",
    used_micro_usd: used,
    included_micro_usd: included,
    projected_micro_usd: projected,
    balance: null,
  };
}

// The prepaid credits of the samples: $200 from December 8, seen eight
// hours in with six rounds finished, and at the instant they start.
const [seen, fresh] = samples.CreditBalance as CreditBalance[];

describe("balanceView", () => {
  it("fills the ring with the share of the amount used and passes on the projection", () => {
    const view = balanceView(seen);

    expect(view.amount).toBe(200_000_000);
    expect(view.used).toBe(610_000);
    expect(view.left).toBe(199_390_000);
    expect(view.since).toBe("2026-12-08T00:00:00Z");
    expect(view.ring).toBeCloseTo(0.00305);
    expect(view.perDay).toBe(1_830_000);
    expect(view.roundsFinished).toBe(6);
    expect(view.perRound).toBe(90_000);
    expect(view.roundsLeft).toBe(2215);
    expect(view.usedUp).toBe(false);
  });

  it("has nothing to project before a round is finished", () => {
    const view = balanceView(fresh);

    expect(view.ring).toBe(0);
    expect(view.left).toBe(view.amount);
    expect(view.perDay).toBeNull();
    expect(view.perRound).toBeNull();
    expect(view.roundsLeft).toBeNull();
    expect(view.usedUp).toBe(false);
  });

  it("says the credits are used up once nothing is left, the ring full", () => {
    const view = balanceView({
      ...seen,
      used_micro_usd: 212_000_000,
      left_micro_usd: 0,
      rounds_left: 0,
    });

    expect(view.ring).toBe(1);
    expect(view.usedUp).toBe(true);
    expect(view.roundsLeft).toBe(0);
  });
});

describe("budgetView with an allowance", () => {
  it("fills the ring and the bar with the share of the allowance used", () => {
    const view = budgetView(budget(23_400_000, 100_000_000, 93_600_000));

    expect(view.ring).toBeCloseTo(0.234);
    expect(view.usedBar).toBeCloseTo(23.4);
    expect(view.projectedBar).toBeCloseTo(93.6);
    expect(view.usedUp).toBe(false);
    expect(view.overPace).toBe(false);
  });

  it("warns when the pace runs past the allowance, and caps the bar", () => {
    const view = budgetView(budget(40_000_000, 100_000_000, 160_000_000));

    expect(view.projectedBar).toBe(100);
    expect(view.overPace).toBe(true);
    expect(view.usedUp).toBe(false);
  });

  it("says the allowance is used up, the ring full", () => {
    const view = budgetView(budget(112_000_000, 100_000_000, 300_000_000));

    expect(view.ring).toBe(1);
    expect(view.usedBar).toBe(100);
    expect(view.usedUp).toBe(true);
    expect(view.overPace).toBe(false);
  });

  it("has no projection at the very start of the month", () => {
    const view = budgetView(budget(0, 100_000_000, null));

    expect(view.projected).toBeNull();
    expect(view.projectedBar).toBe(0);
  });
});

describe("budgetView without an allowance", () => {
  it("fills no ring and compares the used amount with the projection", () => {
    const view = budgetView(budget(307_650, null, 1_438_514));

    expect(view.included).toBeNull();
    expect(view.ring).toBe(0);
    expect(view.projectedBar).toBe(100);
    expect(view.usedBar).toBeCloseTo((307_650 / 1_438_514) * 100);
    expect(view.usedUp).toBe(false);
    expect(view.overPace).toBe(false);
  });

  it("treats an allowance of zero as none", () => {
    expect(budgetView(budget(10, 0, 20)).included).toBeNull();
  });

  it("draws nothing before anything was used", () => {
    const view = budgetView(budget(0, null, 0));

    expect(view.usedBar).toBe(0);
    expect(view.projectedBar).toBe(0);
  });
});
