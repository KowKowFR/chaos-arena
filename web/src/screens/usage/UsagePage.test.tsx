import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  answer,
  fakeApi,
  sampleAnswers,
  type FakeApi,
  type FakeRequest,
} from "../../api/fakeApi.ts";
import {
  FakeEventSource,
  installFakeEventSource,
} from "../../live/fakeEventSource.ts";
import { TOURNAMENT, event, opened, usage } from "../../live/fixtures.ts";
import { ingest, liveStore, type LiveEvent } from "../../live/index.ts";
import { initialLiveState } from "../../live/store.ts";
import {
  fakeIntersectionObserver,
  fakeReducedMotion,
} from "../../motion/testing.ts";
import { renderApp } from "../../test/renderApp.tsx";
import { samples } from "../../types/generated/samples.ts";
import type {
  CreditBalance,
  CreditBudget,
  RoundSummary,
  UsageReport,
  UsageTotals,
} from "../../types/index.ts";
import blocks from "./blocks.module.css";

// The running round of the samples: round 3 of the sample tournament.
const ROUND_3 = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

/** A copy of a sample report, safe to change. */
function sample(period: "round" | "tournament" | "month"): UsageReport {
  const found = samples.UsageReport.find((report) => report.period === period);
  return JSON.parse(JSON.stringify(found)) as UsageReport;
}

/** A fake referee that answers `usage` with `report`, whatever the scope. */
function referee(report: UsageReport): FakeApi {
  return fakeApi({ ...sampleAnswers(), usage: answer.json(report) });
}

/**
 * Opens the screen inside the real shell and waits for its header. The code
 * of the screen loads on demand: on a cold or busy machine that can take
 * longer than the default second of `findBy*`.
 */
async function openUsage(api: FakeApi = fakeApi(sampleAnswers())) {
  renderApp("/usage", { api });
  await screen.findByRole(
    "heading",
    { level: 1, name: "Usage" },
    { timeout: 5_000 },
  );
  return api;
}

/** Opens the screen and waits for the report to be shown. */
async function openReport(api: FakeApi = fakeApi(sampleAnswers())) {
  await openUsage(api);
  await screen.findByText("Tokens consumed");
  return api;
}

function receive(...events: LiveEvent[]): void {
  act(() => ingest(liveStore, events));
}

/**
 * Fakes what the animations run on (intervals and animation frames) and
 * leaves `setTimeout` alone: Testing Library waits on it in `findBy*`.
 */
function fakeAnimationClock() {
  vi.useFakeTimers({
    toFake: [
      "setInterval",
      "clearInterval",
      "requestAnimationFrame",
      "cancelAnimationFrame",
      "performance",
      "Date",
    ],
  });
}

/** Lets `ms` of animation time pass, 50 ms at a time. */
function advance(ms: number) {
  for (let elapsed = 0; elapsed < ms; elapsed += 50) {
    act(() => vi.advanceTimersByTime(Math.min(50, ms - elapsed)));
  }
}

const periodButton = (name: string) => screen.getByRole("button", { name });
function choose(period: string) {
  act(() => {
    fireEvent.click(periodButton(period));
  });
}
const usageRequests = (api: FakeApi) =>
  api.requestsTo("usage").map((request: FakeRequest) => request.url);

/** The card of the figure named `label`. */
function kpi(label: string): HTMLElement {
  const term = screen
    .getAllByRole("term")
    .find((element) => element.textContent?.startsWith(label));
  if (!term?.parentElement) {
    throw new Error(`no figure named "${label}"`);
  }
  return term.parentElement;
}
const value = (label: string) =>
  within(kpi(label)).getAllByRole("definition")[0];
/** The figure as it is on screen, while it counts up. */
function shown(label: string): string | null {
  const element = value(label);
  return (element.querySelector('[aria-hidden="true"]') ?? element).textContent;
}
/** The figure as assistive technology reads it: the final value. */
function spoken(label: string): string | null | undefined {
  return value(label).querySelector('[aria-hidden="true"]')
    ?.previousElementSibling?.textContent;
}
const subline = (label: string) =>
  within(kpi(label)).getAllByRole("definition")[1].textContent;

const region = (name: string | RegExp) =>
  within(screen.getByRole("region", { name }));

/** The row of the per-round table whose first cell is `number`. */
function roundRow(number: string): HTMLElement {
  const row = region(/^Per-round detail/)
    .getAllByRole("row")
    .find((candidate) => candidate.firstElementChild?.textContent === number);
  if (row === undefined) {
    throw new Error(`no row for round ${number}`);
  }
  return row;
}

beforeEach(() => {
  installFakeEventSource();
  liveStore.setState(initialLiveState(), true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("UsagePage, the frame", () => {
  it("names the screen and shows the header of the mockup", async () => {
    await openUsage();

    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    expect(screen.getByText("Claude usage · plan API credits")).toBeVisible();
    expect(screen.getByText("Tokens and credits")).toBeVisible();
    const periods = screen.getByRole("group", { name: "Period" });
    expect(
      within(periods)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["This round", "This tournament", "This month"]);
    expect(periodButton("This tournament")).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("says what is loading while the report is awaited", async () => {
    await openUsage(fakeApi({ ...sampleAnswers(), usage: answer.pending() }));

    expect(screen.getByRole("status")).toHaveTextContent("Loading the usage…");
  });

  it("shows nothing of the mockup's sample data", async () => {
    fakeReducedMotion(true);
    await openReport(referee(sample("month")));

    const content = screen.getByRole("main").textContent;
    for (const mockup of ["Max plan", "$100", "#04", "Sample data", "promql"]) {
      expect(content).not.toContain(mockup);
    }
  });
});

describe("UsagePage, periods and scopes", () => {
  it("asks for the latest tournament until the stream names one", async () => {
    const api = await openReport();

    expect(usageRequests(api)).toEqual(["/api/usage?period=tournament"]);
  });

  it("asks for the latest round and the month when the stream knows nothing", async () => {
    const api = await openReport();

    choose("This round");
    expect(
      await screen.findByText("Cumulative tokens · round 03"),
    ).toBeVisible();
    choose("This month");
    expect(await screen.findByText("Tokens per day · December")).toBeVisible();

    expect(usageRequests(api)).toEqual([
      "/api/usage?period=tournament",
      "/api/usage?period=round",
      "/api/usage?period=month",
    ]);
    expect(periodButton("This month")).toHaveAttribute("aria-pressed", "true");
  });

  it("asks for the round and the tournament the stream is playing", async () => {
    receive(opened(1, ROUND_3, 3));
    const api = await openReport();

    choose("This round");
    await screen.findByText("Cumulative tokens · round 03");

    expect(usageRequests(api)).toEqual([
      `/api/usage?period=tournament&tournament_id=${TOURNAMENT}`,
      `/api/usage?period=round&round_id=${ROUND_3}`,
    ]);
  });

  it("follows the round the stream opens next", async () => {
    receive(opened(1, ROUND_3, 3));
    const api = await openReport();
    choose("This round");
    await screen.findByText("Cumulative tokens · round 03");

    const next = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d04";
    receive(opened(2, next, 4));

    expect(usageRequests(api).at(-1)).toBe(
      `/api/usage?period=round&round_id=${next}`,
    );
  });

  it("keeps the report on screen while the stream names the tournament it shows", async () => {
    fakeReducedMotion(true);
    const named = answer.held();
    const api = fakeApi({
      ...sampleAnswers(),
      usage: (request) =>
        request.search.has("tournament_id")
          ? named
          : answer.json(sample("tournament")),
    });
    await openReport(api);

    receive(opened(1, ROUND_3, 3));

    expect(usageRequests(api)).toHaveLength(2);
    expect(screen.queryByText("Loading the usage…")).not.toBeInTheDocument();
    expect(shown("Tokens consumed")).toBe("56,550");

    await act(async () => named.release(answer.json(sample("tournament"))));
    expect(shown("Tokens consumed")).toBe("56,550");
  });

  it("shows the loading state, not the old numbers, when the period changes", async () => {
    fakeReducedMotion(true);
    await openReport(
      fakeApi({
        ...sampleAnswers(),
        usage: (request) =>
          request.search.get("period") === "month"
            ? answer.pending()
            : answer.json(sample("tournament")),
      }),
    );

    choose("This month");

    expect(screen.getByRole("status")).toHaveTextContent("Loading the usage…");
    expect(screen.queryByText("Tokens consumed")).not.toBeInTheDocument();
  });
});

describe("UsagePage, the four figures", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("reads the totals of the tournament", async () => {
    await openReport();

    expect(shown("Tokens consumed")).toBe("56,550");
    expect(subline("Tokens consumed")).toBe("3 of 20 rounds · in progress");
    expect(shown("Credits used")).toBe("$0.27");
    expect(within(kpi("Credits used")).getByText("Estimate")).toBeVisible();
    expect(subline("Credits used")).toBe("Red $0.05 · Blue $0.22");
    expect(shown("Tokens per won round")).toBe("37,710");
    expect(subline("Tokens per won round")).toBe(
      "Blue, average over the period",
    );
    expect(value("Tokens consumed")).toHaveClass("tabular-nums");
  });

  it("derives the current rate from the calls of the last minute", async () => {
    await openReport();

    // 4,570 and 4,340 tokens 25 s and 48 s before the report: 8,910 / 60.
    expect(value("Current rate")).toHaveTextContent(/^149 tok\/s/);
    expect(
      within(kpi("Current rate")).getByText(
        "Tokens per second over the last minute.",
      ),
    ).toBeInTheDocument();
  });

  it("reads a round being played, which no round resolved yet", async () => {
    await openReport(referee(sample("round")));

    expect(shown("Tokens consumed")).toBe("12,220");
    expect(subline("Tokens consumed")).toBe("Round 03 · in progress");
    expect(shown("Tokens per won round")).toBe("–");
    expect(subline("Tokens per won round")).toBe("No round resolved yet");
  });

  it("shows zeros and says why when nothing was played this month", async () => {
    await openReport(referee(sample("month")));

    expect(shown("Tokens consumed")).toBe("0");
    expect(subline("Tokens consumed")).toBe("0 tournaments · 0 rounds");
    expect(shown("Credits used")).toBe("$0.00");
    expect(subline("Credits used")).toBe("No model call yet");
    expect(shown("Tokens per won round")).toBe("–");
    expect(value("Current rate")).toHaveTextContent(/^0 tok\/s/);
  });

  it("says when there is no round or tournament at all", async () => {
    const none = sample("tournament");
    none.tournament = null;
    await openReport(referee(none));

    expect(subline("Tokens consumed")).toBe("No tournament played yet");
  });

  it("says whether the figures are live", async () => {
    await openReport();

    expect(
      within(kpi("Tokens consumed")).getByText("connecting…"),
    ).toBeVisible();

    act(() => FakeEventSource.latest.open());

    const live = within(kpi("Tokens consumed")).getByText("live");
    expect(live.querySelector(".ca-live")).toHaveAttribute(
      "aria-hidden",
      "true",
    );
  });
});

describe("UsagePage, live calls", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("adds the calls the stream delivers after the report, and only those", async () => {
    await openReport();

    // 1,610 tokens and $0.005 each. The report counts up to seq 316.
    receive(
      usage(316, "blue", ROUND_3),
      usage(317, "blue", ROUND_3),
      usage(318, "red", ROUND_3),
    );

    expect(shown("Tokens consumed")).toBe("59,770");
    expect(shown("Credits used")).toBe("$0.28");
    const row = roundRow("03");
    expect(within(row).getByText("4,920")).toBeVisible();
    expect(within(row).getByText("10,520")).toBeVisible();
    // Their models are not in the catalogue: shown by their id.
    expect(
      region("Breakdown by model").getByText("claude-blue"),
    ).toBeInTheDocument();
  });

  it("does not count them again once the next report counts them", async () => {
    const first = sample("tournament");
    const next = sample("tournament");
    next.last_seq = 318;
    const add = (totals: UsageTotals, calls: number) => {
      totals.calls += calls;
      totals.total_tokens += 1610 * calls;
      totals.cost_micro_usd += 5000 * calls;
    };
    add(next.totals.red, 1);
    add(next.totals.blue, 1);
    add(next.totals.total, 2);
    const api = fakeApi({
      ...sampleAnswers(),
      usage: [answer.json(first), answer.json(next)],
    });
    await openReport(api);
    receive(usage(317, "blue", ROUND_3), usage(318, "red", ROUND_3));
    expect(shown("Tokens consumed")).toBe("59,770");

    // The tab comes back: the report of a running tournament is refetched.
    await act(async () => {
      window.dispatchEvent(new Event("visibilitychange"));
    });

    expect(api.requestsTo("usage")).toHaveLength(2);
    expect(shown("Tokens consumed")).toBe("59,770");
  });

  it("puts a new call at the top of the recent calls", async () => {
    await openReport();

    receive(usage(317, "red", ROUND_3));

    const list = screen.getByRole("list", {
      name: "Latest model calls, newest first",
    });
    expect(within(list).getAllByRole("listitem")[0]).toHaveTextContent(
      /^Red, claude-red, 1,610 tokens, estimated cost \$0\.01, at /,
    );
  });
});

describe("UsagePage, the token chart", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("draws the tokens of each round of the tournament, with a text alternative", async () => {
    await openReport();

    const chart = region("Tokens per round · Red AI vs Blue AI");
    const image = chart.getByRole("img", {
      name: "Tokens over the period, Blue stacked above Red",
    });
    expect(image).toHaveAccessibleDescription(
      "Over 3 rounds: Red 9,930 tokens, Blue 46,620 tokens. Round 02 used the most: 27,310 tokens.",
    );
    expect(chart.getByRole("list", { name: "Sides" }).textContent).toBe(
      "BlueRed",
    );
    expect(chart.getByText("R01")).toBeInTheDocument();
    expect(chart.getByText("R03")).toBeInTheDocument();
  });

  it("draws the running sum of a round over its clock", async () => {
    await openReport(referee(sample("round")));

    const chart = region("Cumulative tokens · round 03");
    expect(chart.getByText("05:00")).toBeInTheDocument();
    expect(chart.getByText("10:00")).toBeInTheDocument();
    expect(chart.getByRole("img")).toHaveAccessibleDescription(
      "Running total of round 03: Red 3,310 tokens, Blue 8,910 tokens.",
    );
  });

  it("says when the period has no token", async () => {
    await openReport(referee(sample("month")));

    const chart = region("Tokens per day · December");
    expect(chart.getByRole("img")).toHaveAccessibleDescription(
      "No tokens used in this period yet.",
    );
    expect(
      chart.getAllByText("No tokens used in this period yet."),
    ).toHaveLength(2);
  });
});

describe("UsagePage, the model donut", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("shares the tokens between the models, named by the catalogue, with their sides", async () => {
    await openReport();

    const donut = region("Breakdown by model");
    expect(
      donut.getByRole("img", {
        name: "Tokens by model: Claude Opus 5.5 82%, Claude Sonnet 5.5 18%",
      }),
    ).toBeInTheDocument();
    const [opus, sonnet] = donut.getAllByRole("listitem");
    expect(opus).toHaveTextContent(/^Claude Opus 5\.5.*82%.*Blue/);
    expect(sonnet).toHaveTextContent(/^Claude Sonnet 5\.5.*18%.*Red/);
    expect(donut.getByText("57K")).toBeInTheDocument();
  });

  it("says what each model cost, under its share, as an estimate", async () => {
    await openReport();

    const donut = region("Breakdown by model");
    expect(donut.getByText("Estimate").className).toMatch(/amber/);
    const [opus, sonnet] = donut.getAllByRole("listitem");
    // On screen: the side that called it, and what it cost at the right.
    expect(within(opus).getByText("Blue")).toBeVisible();
    expect(within(opus).getByText("$0.22")).toHaveClass("tabular-nums");
    expect(within(sonnet).getByText("Red")).toBeVisible();
    expect(within(sonnet).getByText("$0.05")).toBeVisible();
    // Read aloud as a sentence, in place of the line.
    expect(
      within(opus).getByText("Blue, estimated cost $0.22."),
    ).toBeInTheDocument();
    expect(within(opus).getByText("$0.22")).toHaveAttribute(
      "aria-hidden",
      "true",
    );
  });

  it("splits the cost of a model between the sides that called it, live", async () => {
    await openReport();

    // Red calls Opus too, after the report: $0.012 more for the model.
    receive(
      event(
        317,
        {
          type: "llm.usage",
          data: {
            round_id: ROUND_3,
            side: "red",
            model: "claude-opus-5-5",
            input_tokens: 1000,
            output_tokens: 100,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
            duration_ms: 1500,
            cost_micro_usd: 12_000,
          },
        },
        { roundId: ROUND_3 },
      ),
    );

    const [opus] = region("Breakdown by model").getAllByRole("listitem");
    expect(within(opus).getByText("Red $0.01 · Blue $0.22")).toBeVisible();
    expect(within(opus).getByText("$0.24")).toBeVisible();
    expect(
      within(opus).getByText(
        "Red and Blue, estimated cost $0.24: Red $0.01, Blue $0.22.",
      ),
    ).toBeInTheDocument();
  });

  it("shows a model by its id when the catalogue does not name it", async () => {
    await openReport(
      fakeApi({
        ...sampleAnswers(),
        models: answer.refereeError("not_found"),
      }),
    );

    expect(
      region("Breakdown by model").getByText("claude-opus-5-5"),
    ).toHaveClass(blocks.modelId);
    expect(
      region("Blue efficiency by model").getByText("claude-opus-5-5"),
    ).toBeInTheDocument();
  });

  it("says when no model answered a call", async () => {
    await openReport(referee(sample("month")));

    const donut = region("Breakdown by model");
    expect(donut.getByText("No model call in this period yet.")).toBeVisible();
    expect(
      donut.getByRole("img", { name: "Tokens by model: no model call" }),
    ).toBeInTheDocument();
    // No cost to qualify.
    expect(donut.queryByText("Estimate")).not.toBeInTheDocument();
  });
});

describe("UsagePage, the budget", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  function withBudget(budget: Partial<CreditBudget>): UsageReport {
    const report = sample("tournament");
    report.budget = { ...report.budget, ...budget };
    return report;
  }

  it("fills the ring with the share of the monthly allowance and projects the month", async () => {
    await openReport(
      referee(
        withBudget({
          used_micro_usd: 23_400_000,
          included_micro_usd: 100_000_000,
          projected_micro_usd: 93_600_000,
        }),
      ),
    );

    const budget = region("Budget");
    expect(
      budget.getByRole("img", { name: "23% of this month's API credits used" }),
    ).toBeInTheDocument();
    expect(budget.getByText("$23.40 of $100")).toBeVisible();
    expect(budget.getByText("Resets on January 1")).toBeVisible();
    expect(budget.getByText("$93.60")).toBeVisible();
    expect(budget.getByText("Credits do not roll over.")).toBeVisible();
    expect(budget.getByText("Estimate")).toBeVisible();
    expect(budget.queryByText(/not configured/)).not.toBeInTheDocument();
    expect(budget.queryByText(/At this pace/)).not.toBeInTheDocument();
  });

  it("shows what was used, without a total, while no allowance is configured", async () => {
    await openReport(
      referee(
        withBudget({ used_micro_usd: 307_650, included_micro_usd: null }),
      ),
    );

    const budget = region("Budget");
    expect(
      budget.getByText("Allowance not configured on the referee"),
    ).toBeVisible();
    expect(budget.getByText("$0.31 used")).toBeVisible();
    expect(
      budget.getByRole("img", {
        name: "$0.31 of API credits used this month, no allowance configured",
      }),
    ).toBeInTheDocument();
    expect(budget.getByText("$1.44")).toBeVisible();
    expect(screen.getByRole("main").textContent).not.toContain("$100");
  });

  it("warns when the month will outrun the allowance", async () => {
    await openReport(
      referee(
        withBudget({
          used_micro_usd: 40_000_000,
          included_micro_usd: 100_000_000,
          projected_micro_usd: 160_000_000,
        }),
      ),
    );

    expect(
      region("Budget").getByText(
        "At this pace, the allowance runs out before the end of the month.",
      ),
    ).toBeVisible();
  });

  it("says when the allowance is used up", async () => {
    await openReport(
      referee(
        withBudget({
          used_micro_usd: 112_000_000,
          included_micro_usd: 100_000_000,
          projected_micro_usd: 300_000_000,
        }),
      ),
    );

    const budget = region("Budget");
    expect(budget.getByText("The monthly allowance is used up.")).toBeVisible();
    expect(
      budget.getByRole("img", {
        name: "112% of this month's API credits used",
      }),
    ).toBeInTheDocument();
  });

  it("has no projection at the very start of the month", async () => {
    await openReport(
      referee(withBudget({ used_micro_usd: 0, projected_micro_usd: null })),
    );

    const budget = region("Budget");
    expect(
      budget.getByText("Too early in the month to project."),
    ).toBeVisible();
    expect(
      budget.getByText("End-of-month projection").nextElementSibling,
    ).toHaveTextContent("–");
  });
});

describe("UsagePage, the prepaid credits", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  // The budget of a referee told $200 of credits from December 8, from the
  // samples of the Rust serializer: seen eight hours in, six rounds
  // finished on the credits.
  const [, , prepaid] = samples.CreditBudget as CreditBudget[];
  const [seen, fresh] = samples.CreditBalance as CreditBalance[];

  function withBalance(balance: Partial<CreditBalance>): UsageReport {
    const report = sample("tournament");
    report.budget = { ...prepaid, balance: { ...seen, ...balance } };
    return report;
  }

  /** The figure at the right of the row labelled `label`. */
  function row(label: string): HTMLElement | null {
    return region("Budget").getByText(label).nextElementSibling as HTMLElement;
  }

  it("shows what is used of the amount, what is left and how long it lasts", async () => {
    await openReport(referee(withBalance({})));

    const budget = region("Budget");
    expect(
      budget.getByRole("img", { name: "<1% of the API credits used" }),
    ).toBeInTheDocument();
    expect(budget.getByText("API credits")).toBeVisible();
    expect(budget.getByText("$0.61 used of $200 since Dec 8")).toBeVisible();
    expect(budget.getByText("$199.39 left")).toBeVisible();
    expect(row("Spending")).toHaveTextContent("$1.83 a day");
    expect(row("Rounds left at the average")).toHaveTextContent("about 2,215");
    expect(
      budget.getByText(
        "$0.09 a round on average, over the 6 rounds finished on the credits since Dec 8.",
      ),
    ).toBeVisible();
    // An estimate: the badge, and where the real balance is.
    expect(budget.getByText("Estimate")).toBeVisible();
    expect(
      budget.getByText(
        "Estimated from the agents' own costs: the bill is the one in the Claude Console.",
      ),
    ).toBeVisible();
    // None of the month: the credits do not reset.
    expect(budget.queryByText(/this month/)).not.toBeInTheDocument();
    expect(budget.queryByText(/Resets on/)).not.toBeInTheDocument();
    expect(budget.queryByText(/not configured/)).not.toBeInTheDocument();
    expect(budget.queryByText(/used up/)).not.toBeInTheDocument();
  });

  it("counts no rounds left before a round is finished on the credits", async () => {
    await openReport(referee(withBalance(fresh)));

    const budget = region("Budget");
    expect(budget.getByText("$0.00 used of $200 since Dec 8")).toBeVisible();
    expect(budget.getByText("$200.00 left")).toBeVisible();
    expect(row("Spending")).toHaveTextContent("–");
    expect(row("Rounds left at the average")).toHaveTextContent("–");
    expect(
      budget.getByText(
        "No round finished on the credits yet, so no average to count the rounds left with.",
      ),
    ).toBeVisible();
    expect(
      budget.getByRole("img", { name: "0% of the API credits used" }),
    ).toBeInTheDocument();
  });

  it("speaks of the one round when the average is over a single round", async () => {
    await openReport(
      referee(
        withBalance({
          rounds_finished: 1,
          used_per_round_micro_usd: 120_000,
          rounds_left: 1661,
        }),
      ),
    );

    expect(
      region("Budget").getByText(
        "$0.12 for the one round finished on the credits since Dec 8.",
      ),
    ).toBeVisible();
    expect(row("Rounds left at the average")).toHaveTextContent("about 1,661");
  });

  it("says when the credits are used up", async () => {
    await openReport(
      referee(
        withBalance({
          used_micro_usd: 212_500_000,
          left_micro_usd: 0,
          rounds_left: 0,
        }),
      ),
    );

    const budget = region("Budget");
    expect(budget.getByText("$0.00 left")).toBeVisible();
    expect(
      budget.getByText("By this estimate, the credits are used up."),
    ).toBeVisible();
    expect(
      budget.getByRole("img", { name: "106% of the API credits used" }),
    ).toBeInTheDocument();
    expect(row("Rounds left at the average")).toHaveTextContent("about 0");
  });
});

describe("UsagePage, Blue efficiency by model", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("gives Blue's tokens per resolved round with each model, lower being better", async () => {
    await openReport();

    const card = region("Blue efficiency by model");
    expect(
      card.getByText("Tokens spent per resolved round · lower is better"),
    ).toBeVisible();
    const [opus] = card.getAllByRole("listitem");
    expect(opus).toHaveTextContent(
      /^Claude Opus 5\.5.*37,710.*Resolves 50% of 2 rounds$/,
    );
  });

  it("has no figure for a model that resolved nothing", async () => {
    await openReport(referee(sample("round")));

    const [opus] = region("Blue efficiency by model").getAllByRole("listitem");
    expect(opus).toHaveTextContent(/–No finished round counted yet$/);
  });

  it("says when no model played Blue", async () => {
    await openReport(referee(sample("month")));

    expect(
      region("Blue efficiency by model").getByText(
        "No model played Blue in this period.",
      ),
    ).toBeVisible();
  });
});

describe("UsagePage, recent calls", () => {
  it("shows six calls and gives every call, still, to assistive technology", async () => {
    fakeReducedMotion(true);
    await openReport();

    const card = region("Recent calls");
    const lists = card.getAllByRole("list", { hidden: true });
    const rotating = lists.find(
      (list) => list.getAttribute("aria-hidden") === "true",
    );
    expect(rotating?.querySelectorAll("li")).toHaveLength(6);
    expect(rotating?.querySelector("li")?.textContent).toBe(
      "Blue · Claude Opus 5.54,570 tok$0.02",
    );

    const full = card.getByRole("list", {
      name: "Latest model calls, newest first",
    });
    const items = within(full).getAllByRole("listitem");
    expect(items).toHaveLength(13);
    expect(items[0]).toHaveTextContent(
      "Blue, Claude Opus 5.5, 4,570 tokens, estimated cost $0.02, at 15:06:35 UTC",
    );
    expect(full.closest("[aria-live]")).toBeNull();
  });

  it("gives what each call cost, as an estimate", async () => {
    fakeReducedMotion(true);
    await openReport();

    const card = region("Recent calls");
    expect(card.getByText("Estimate").className).toMatch(/amber/);
    const rotating = card
      .getAllByRole("list", { hidden: true })
      .find((list) => list.getAttribute("aria-hidden") === "true");
    // $0.02185, $0.0205, $0.01675, $0.0259, $0.02455, $0.0232.
    expect(
      Array.from(
        rotating?.querySelectorAll("li > :last-child") ?? [],
        (cost) => cost.textContent,
      ),
    ).toEqual(["$0.02", "$0.02", "$0.02", "$0.03", "$0.02", "$0.02"]);
  });

  it("moves on by one call every 1.2 s, only while on screen", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    const first = () =>
      region("Recent calls")
        .getAllByRole("list", { hidden: true })
        .find((list) => list.getAttribute("aria-hidden") === "true")
        ?.querySelector("li")?.textContent;
    const start = first();

    advance(2400);
    expect(first()).toBe(start);

    observer.show();
    advance(1200);
    expect(first()).toBe("Blue · Claude Opus 5.54,340 tok$0.02");
    advance(1200);
    expect(first()).toBe("Red · Claude Sonnet 5.53,310 tok$0.02");
  });

  it("does not move under reduced motion", async () => {
    fakeReducedMotion(true);
    fakeAnimationClock();
    await openReport();
    const first = () =>
      region("Recent calls")
        .getAllByRole("list", { hidden: true })
        .find((list) => list.getAttribute("aria-hidden") === "true")
        ?.querySelector("li")?.textContent;
    const start = first();

    advance(5000);

    expect(first()).toBe(start);
  });

  it("says when there is no call", async () => {
    fakeReducedMotion(true);
    await openReport(referee(sample("month")));

    expect(
      region("Recent calls").getByText("No model call in this period yet."),
    ).toBeVisible();
    expect(
      region("Recent calls").queryByText("Estimate"),
    ).not.toBeInTheDocument();
  });
});

describe("UsagePage, the per-round table", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("lists the rounds with their tokens, volume, cost and winner", async () => {
    await openReport();

    const table = region("Per-round detail · Red AI vs Blue AI").getByRole(
      "table",
    );
    expect(
      within(table)
        .getAllByRole("columnheader")
        .map((header) => header.textContent),
    ).toEqual([
      "Round",
      "Fault",
      "Red tokens",
      "Blue tokens",
      "Volume",
      "CostEstimate",
      "Winner",
    ]);
    const rows = within(table).getAllByRole("row").slice(1);
    expect(
      rows.map((row) =>
        within(row)
          .getAllByRole("cell")
          .map((cell) => cell.textContent),
      ),
    ).toEqual([
      [
        "01",
        "Pod killed",
        "3,310",
        "13,710",
        "17,020 tokens: Red 19%, Blue 81%",
        "$0.08",
        "Blue",
      ],
      [
        "02",
        "Packet loss",
        "3,310",
        "24,000",
        "27,310 tokens: Red 12%, Blue 88%",
        "$0.13",
        "Red",
      ],
      [
        "03",
        "hidden until the end",
        "3,310",
        "8,910",
        "12,220 tokens: Red 27%, Blue 73%",
        "$0.06",
        "in progress",
      ],
    ]);
  });

  it("draws each round on the scale of the largest one", async () => {
    await openReport();

    const rows = region(/^Per-round detail/)
      .getAllByRole("row")
      .slice(1);
    const bars = rows.map((row) =>
      Array.from(
        row.querySelectorAll<HTMLElement>('[aria-hidden="true"] > div'),
        (bar) => bar.style.width,
      ),
    );
    expect(bars[1]).toEqual(["12.1%", "87.9%"]);
    expect(bars[0]).toEqual(["12.1%", "50.2%"]);
  });

  it("says when a finished round had no attack and no winner", async () => {
    const report = sample("round");
    const [summary] = report.rounds;
    const ended: RoundSummary = {
      ...summary,
      round: {
        ...summary.round,
        phase: "finished",
        finished_at: summary.round.opened_at,
      },
      outcome: "open_timed_out",
    };
    report.rounds = [ended];
    await openReport(referee(report));

    const row = region(/^Per-round detail/).getAllByRole("row")[1];
    expect(within(row).getByText("no attack")).toBeVisible();
    expect(within(row).getByText("no winner")).toBeVisible();
  });

  it("says when a round was stopped, rather than that it had no winner", async () => {
    const report = sample("round");
    const [summary] = report.rounds;
    const stopped: RoundSummary = {
      ...summary,
      round: {
        ...summary.round,
        phase: "finished",
        finished_at: summary.round.opened_at,
      },
      outcome: "stopped",
    };
    report.rounds = [stopped];
    await openReport(referee(report));

    const row = region(/^Per-round detail/).getAllByRole("row")[1];
    expect(within(row).getByText("stopped")).toBeVisible();
    expect(within(row).queryByText("no winner")).not.toBeInTheDocument();
  });

  it("says when there is no round", async () => {
    await openReport(referee(sample("month")));

    const table = region("Per-round detail");
    expect(table.getByText("No round played yet.")).toBeVisible();
    expect(table.queryByRole("table")).not.toBeInTheDocument();
  });

  it("names the tournament it shows for the month", async () => {
    const month = sample("month");
    const tournament = sample("tournament");
    month.tournament = tournament.tournament;
    month.rounds = tournament.rounds;
    await openReport(referee(month));

    expect(
      region("Per-round detail · Red AI vs Blue AI").getByText(
        "Latest tournament of the month",
      ),
    ).toBeVisible();
  });
});

describe("UsagePage, the count-up", () => {
  it("counts up once the screen is in sight, giving the final value to assistive technology", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();

    expect(shown("Tokens consumed")).toBe("0");
    expect(spoken("Tokens consumed")).toBe("56,550");
    expect(shown("Credits used")).toBe("$0.00");

    observer.show();
    advance(500);
    const halfway = Number(shown("Tokens consumed")?.replaceAll(",", ""));
    expect(halfway).toBeGreaterThan(40_000);
    expect(halfway).toBeLessThan(56_550);

    advance(600);
    expect(shown("Tokens consumed")).toBe("56,550");
    expect(shown("Credits used")).toBe("$0.27");
    expect(shown("Tokens per won round")).toBe("37,710");
  });

  it("grows the donut, the ring and the bars with it", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    const opusArc = () =>
      region("Breakdown by model")
        .getByRole("img")
        .querySelectorAll("circle")[1];
    const opusBar = () =>
      region("Blue efficiency by model")
        .getByRole("listitem")
        .querySelector<HTMLElement>('[aria-hidden="true"] > div');

    expect(opusArc().style.strokeDasharray).toBe("0 100");
    expect(opusBar()?.style.width).toBe("0%");

    observer.show();
    advance(1100);

    expect(opusArc().style.strokeDasharray).toBe("82.44 17.56");
    expect(opusBar()?.style.width).toBe("75.4%");
  });

  it("starts over when the period changes", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    observer.show();
    advance(1100);
    expect(shown("Tokens consumed")).toBe("56,550");

    choose("This round");
    await screen.findByText("Cumulative tokens · round 03");
    observer.show();

    expect(shown("Tokens consumed")).toBe("0");
    advance(1100);
    expect(shown("Tokens consumed")).toBe("12,220");
  });

  it("is not restarted by the calls of the stream", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    observer.show();
    advance(1100);

    receive(usage(317, "blue", ROUND_3));

    expect(shown("Tokens consumed")).toBe("58,160");
  });

  it("shows the final values at once under reduced motion", async () => {
    fakeReducedMotion(true);
    await openReport();

    expect(shown("Tokens consumed")).toBe("56,550");
    expect(
      region("Breakdown by model")
        .getByRole("img")
        .querySelectorAll("circle")[1].style.strokeDasharray,
    ).toBe("82.44 17.56");
  });

  it("brings the current rate down as the calls grow old", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    observer.show();

    advance(30_000);
    // Only the call 25 s before the report is left in the last minute.
    expect(value("Current rate")).toHaveTextContent(/^76 tok\/s/);

    advance(10_000);
    expect(value("Current rate")).toHaveTextContent(/^0 tok\/s/);
  });
});

describe("UsagePage, failures", () => {
  it.each([
    {
      failure: "the referee is not reachable",
      usage: answer.unreachable(),
      title: "The referee is not reachable",
      retry: true,
    },
    {
      failure: "the referee fails",
      usage: answer.refereeError("internal"),
      title: "The referee failed",
      retry: true,
    },
    {
      failure: "the tournament does not exist",
      usage: answer.refereeError("tournament_not_found"),
      title: "This tournament does not exist",
      retry: false,
    },
    {
      failure: "the request is refused",
      usage: answer.refereeError("invalid_request"),
      title: "The referee refused the request",
      retry: false,
    },
    {
      failure: "another server answers",
      usage: answer.text("<html></html>", { contentType: "text/html" }),
      title: "Unexpected answer",
      retry: true,
    },
  ])(
    "says so when $failure, under the header",
    async ({ usage: failing, title, retry }) => {
      await openUsage(fakeApi({ ...sampleAnswers(), usage: failing }));

      expect(await screen.findByRole("alert")).toHaveTextContent(title);
      expect(screen.getByRole("group", { name: "Period" })).toBeVisible();
      expect(screen.queryByText("Tokens consumed")).not.toBeInTheDocument();
      if (retry) {
        expect(screen.getByRole("button", { name: "Try again" })).toBeVisible();
      } else {
        expect(
          screen.queryByRole("button", { name: "Try again" }),
        ).not.toBeInTheDocument();
      }
    },
  );

  it("says so when the referee does not answer in time", async () => {
    fakeReducedMotion(true);
    await openReport(
      fakeApi({
        ...sampleAnswers(),
        usage: (request) =>
          request.search.get("period") === "month"
            ? answer.pending()
            : answer.json(sample("tournament")),
      }),
    );
    // The request that hangs starts on the test's clock.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    choose("This month");

    // Three attempts of 10 s, retried at once in tests: two have timed out,
    // the third is still awaited.
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(screen.getByRole("status")).toHaveTextContent(
      "The referee is not answering. Trying again…",
    );
    await act(() => vi.advanceTimersByTimeAsync(10_100));

    expect(screen.getByRole("alert")).toHaveTextContent(
      "The referee did not answer in time",
    );
    expect(screen.getByRole("button", { name: "Try again" })).toBeVisible();
  });

  it("keeps the numbers under a notice when a refresh fails", async () => {
    fakeReducedMotion(true);
    const api = fakeApi({
      ...sampleAnswers(),
      usage: [answer.json(sample("tournament")), answer.unreachable()],
    });
    await openReport(api);

    await act(async () => {
      window.dispatchEvent(new Event("visibilitychange"));
    });

    expect(
      await screen.findByText(
        /^The referee is not reachable\. Showing what was loaded at \d\d:\d\d\.$/,
      ),
    ).toBeVisible();
    expect(shown("Tokens consumed")).toBe("56,550");
  });
});
