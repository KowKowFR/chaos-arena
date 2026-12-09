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
    { level: 1, name: "Consommation" },
    { timeout: 5_000 },
  );
  return api;
}

/** Opens the screen and waits for the report to be shown. */
async function openReport(api: FakeApi = fakeApi(sampleAnswers())) {
  await openUsage(api);
  await screen.findByText("Tokens consommés");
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
  const row = region(/^Détail par manche/)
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
    expect(
      screen.getByText("Consommation Claude · crédits API du forfait"),
    ).toBeVisible();
    expect(screen.getByText("Tokens et crédits")).toBeVisible();
    const periods = screen.getByRole("group", { name: "Période" });
    expect(
      within(periods)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["Cette manche", "Ce tournoi", "Ce mois-ci"]);
    expect(periodButton("Ce tournoi")).toHaveAttribute("aria-pressed", "true");
  });

  it("says what is loading while the report is awaited", async () => {
    await openUsage(fakeApi({ ...sampleAnswers(), usage: answer.pending() }));

    expect(screen.getByRole("status")).toHaveTextContent(
      "Chargement de la consommation…",
    );
  });

  it("shows nothing of the mockup's sample data", async () => {
    fakeReducedMotion(true);
    await openReport(referee(sample("month")));

    const content = screen.getByRole("main").textContent;
    for (const mockup of [
      "Max plan",
      "100\u00a0$",
      "#04",
      "Données d'exemple",
      "promql",
    ]) {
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

    choose("Cette manche");
    expect(await screen.findByText("Tokens cumulés · manche 03")).toBeVisible();
    choose("Ce mois-ci");
    expect(await screen.findByText("Tokens par jour · décembre")).toBeVisible();

    expect(usageRequests(api)).toEqual([
      "/api/usage?period=tournament",
      "/api/usage?period=round",
      "/api/usage?period=month",
    ]);
    expect(periodButton("Ce mois-ci")).toHaveAttribute("aria-pressed", "true");
  });

  it("asks for the round and the tournament the stream is playing", async () => {
    receive(opened(1, ROUND_3, 3));
    const api = await openReport();

    choose("Cette manche");
    await screen.findByText("Tokens cumulés · manche 03");

    expect(usageRequests(api)).toEqual([
      `/api/usage?period=tournament&tournament_id=${TOURNAMENT}`,
      `/api/usage?period=round&round_id=${ROUND_3}`,
    ]);
  });

  it("follows the round the stream opens next", async () => {
    receive(opened(1, ROUND_3, 3));
    const api = await openReport();
    choose("Cette manche");
    await screen.findByText("Tokens cumulés · manche 03");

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
    expect(
      screen.queryByText("Chargement de la consommation…"),
    ).not.toBeInTheDocument();
    expect(shown("Tokens consommés")).toBe("56\u202f550");

    await act(async () => named.release(answer.json(sample("tournament"))));
    expect(shown("Tokens consommés")).toBe("56\u202f550");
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

    choose("Ce mois-ci");

    expect(screen.getByRole("status")).toHaveTextContent(
      "Chargement de la consommation…",
    );
    expect(screen.queryByText("Tokens consommés")).not.toBeInTheDocument();
  });
});

describe("UsagePage, the four figures", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("reads the totals of the tournament", async () => {
    await openReport();

    expect(shown("Tokens consommés")).toBe("56\u202f550");
    expect(subline("Tokens consommés")).toBe("3 manches sur 20 · en cours");
    expect(shown("Crédits utilisés")).toBe("0,27\u00a0$");
    expect(
      within(kpi("Crédits utilisés")).getByText("Estimation"),
    ).toBeVisible();
    expect(subline("Crédits utilisés")).toBe(
      "Red 0,05\u00a0$ · Blue 0,22\u00a0$",
    );
    expect(shown("Tokens par manche gagnée")).toBe("37\u202f710");
    expect(subline("Tokens par manche gagnée")).toBe(
      "Blue, moyenne sur la période",
    );
    expect(value("Tokens consommés")).toHaveClass("tabular-nums");
  });

  it("derives the current rate from the calls of the last minute", async () => {
    await openReport();

    // 4,570 and 4,340 tokens 25 s and 48 s before the report: 8,910 / 60.
    expect(value("Débit actuel")).toHaveTextContent(/^149 tok\/s/);
    expect(
      within(kpi("Débit actuel")).getByText(
        "Tokens par seconde sur la dernière minute.",
      ),
    ).toBeInTheDocument();
  });

  it("reads a round being played, which no round resolved yet", async () => {
    await openReport(referee(sample("round")));

    expect(shown("Tokens consommés")).toBe("12\u202f220");
    expect(subline("Tokens consommés")).toBe("Manche 03 · en cours");
    expect(shown("Tokens par manche gagnée")).toBe("–");
    expect(subline("Tokens par manche gagnée")).toBe(
      "Aucune manche résolue pour l'instant",
    );
  });

  it("shows zeros and says why when nothing was played this month", async () => {
    await openReport(referee(sample("month")));

    expect(shown("Tokens consommés")).toBe("0");
    expect(subline("Tokens consommés")).toBe("0 tournoi · 0 manche");
    expect(shown("Crédits utilisés")).toBe("0,00\u00a0$");
    expect(subline("Crédits utilisés")).toBe(
      "Aucun appel de modèle pour l'instant",
    );
    expect(shown("Tokens par manche gagnée")).toBe("–");
    expect(value("Débit actuel")).toHaveTextContent(/^0 tok\/s/);
  });

  it("says when there is no round or tournament at all", async () => {
    const none = sample("tournament");
    none.tournament = null;
    await openReport(referee(none));

    expect(subline("Tokens consommés")).toBe(
      "Aucun tournoi joué pour l'instant",
    );
  });

  it("says whether the figures are live", async () => {
    await openReport();

    expect(
      within(kpi("Tokens consommés")).getByText("connexion…"),
    ).toBeVisible();

    act(() => FakeEventSource.latest.open());

    const live = within(kpi("Tokens consommés")).getByText("en direct");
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

    expect(shown("Tokens consommés")).toBe("59\u202f770");
    expect(shown("Crédits utilisés")).toBe("0,28\u00a0$");
    const row = roundRow("03");
    expect(within(row).getByText("4 920")).toBeVisible();
    expect(within(row).getByText("10 520")).toBeVisible();
    // Their models are not in the catalogue: shown by their id.
    expect(
      region("Répartition par modèle").getByText("claude-blue"),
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
    expect(shown("Tokens consommés")).toBe("59\u202f770");

    // The tab comes back: the report of a running tournament is refetched.
    await act(async () => {
      window.dispatchEvent(new Event("visibilitychange"));
    });

    expect(api.requestsTo("usage")).toHaveLength(2);
    expect(shown("Tokens consommés")).toBe("59\u202f770");
  });

  it("puts a new call at the top of the recent calls", async () => {
    await openReport();

    receive(usage(317, "red", ROUND_3));

    const list = screen.getByRole("list", {
      name: "Derniers appels de modèle, les plus récents en premier",
    });
    expect(within(list).getAllByRole("listitem")[0]).toHaveTextContent(
      /^Red, claude-red, 1 610 tokens, coût estimé 0,01 \$, à /,
    );
  });
});

describe("UsagePage, the token chart", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("draws the tokens of each round of the tournament, with a text alternative", async () => {
    await openReport();

    const chart = region("Tokens par manche · Red AI vs Blue AI");
    const image = chart.getByRole("img", {
      name: "Tokens sur la période, Blue empilé au-dessus de Red",
    });
    expect(image).toHaveAccessibleDescription(
      "Sur 3 manches : Red 9\u202f930 tokens, Blue 46\u202f620 tokens. La manche 02 a le plus consommé : 27\u202f310 tokens.",
    );
    expect(chart.getByRole("list", { name: "Camps" }).textContent).toBe(
      "BlueRed",
    );
    expect(chart.getByText("M01")).toBeInTheDocument();
    expect(chart.getByText("M03")).toBeInTheDocument();
  });

  it("draws the running sum of a round over its clock", async () => {
    await openReport(referee(sample("round")));

    const chart = region("Tokens cumulés · manche 03");
    expect(chart.getByText("05:00")).toBeInTheDocument();
    expect(chart.getByText("10:00")).toBeInTheDocument();
    expect(chart.getByRole("img")).toHaveAccessibleDescription(
      "Cumul de la manche 03 : Red 3\u202f310 tokens, Blue 8\u202f910 tokens.",
    );
  });

  it("says when the period has no token", async () => {
    await openReport(referee(sample("month")));

    const chart = region("Tokens par jour · décembre");
    expect(chart.getByRole("img")).toHaveAccessibleDescription(
      "Aucun token consommé sur cette période pour l'instant.",
    );
    expect(
      chart.getAllByText(
        "Aucun token consommé sur cette période pour l'instant.",
      ),
    ).toHaveLength(2);
  });
});

describe("UsagePage, the model donut", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("shares the tokens between the models, named by the catalogue, with their sides", async () => {
    await openReport();

    const donut = region("Répartition par modèle");
    expect(
      donut.getByRole("img", {
        name: "Tokens par modèle : Claude Opus 5.5 82\u00a0%, Claude Sonnet 5.5 18\u00a0%",
      }),
    ).toBeInTheDocument();
    const [opus, sonnet] = donut.getAllByRole("listitem");
    expect(opus).toHaveTextContent(/^Claude Opus 5\.5.*82 %.*Blue/);
    expect(sonnet).toHaveTextContent(/^Claude Sonnet 5\.5.*18 %.*Red/);
    expect(donut.getByText("57 k")).toBeInTheDocument();
  });

  it("says what each model cost, under its share, as an estimate", async () => {
    await openReport();

    const donut = region("Répartition par modèle");
    expect(donut.getByText("Estimation").className).toMatch(/amber/);
    const [opus, sonnet] = donut.getAllByRole("listitem");
    // On screen: the side that called it, and what it cost at the right.
    expect(within(opus).getByText("Blue")).toBeVisible();
    expect(within(opus).getByText("0,22 $")).toHaveClass("tabular-nums");
    expect(within(sonnet).getByText("Red")).toBeVisible();
    expect(within(sonnet).getByText("0,05 $")).toBeVisible();
    // Read aloud as a sentence, in place of the line.
    expect(
      within(opus).getByText("Blue, coût estimé 0,22 $."),
    ).toBeInTheDocument();
    expect(within(opus).getByText("0,22 $")).toHaveAttribute(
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

    const [opus] = region("Répartition par modèle").getAllByRole("listitem");
    expect(within(opus).getByText("Red 0,01 $ · Blue 0,22 $")).toBeVisible();
    expect(within(opus).getByText("0,24 $")).toBeVisible();
    expect(
      within(opus).getByText(
        "Red et Blue, coût estimé 0,24 $ : Red 0,01 $, Blue 0,22 $.",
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
      region("Répartition par modèle").getByText("claude-opus-5-5"),
    ).toHaveClass(blocks.modelId);
    expect(
      region("Efficacité de Blue par modèle").getByText("claude-opus-5-5"),
    ).toBeInTheDocument();
  });

  it("says when no model answered a call", async () => {
    await openReport(referee(sample("month")));

    const donut = region("Répartition par modèle");
    expect(
      donut.getByText(
        "Aucun appel de modèle sur cette période pour l'instant.",
      ),
    ).toBeVisible();
    expect(
      donut.getByRole("img", {
        name: "Tokens par modèle : aucun appel de modèle",
      }),
    ).toBeInTheDocument();
    // No cost to qualify.
    expect(donut.queryByText("Estimation")).not.toBeInTheDocument();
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
      budget.getByRole("img", {
        name: "23\u00a0% des crédits API du mois utilisés",
      }),
    ).toBeInTheDocument();
    expect(budget.getByText("23,40 $ sur 100 $")).toBeVisible();
    expect(budget.getByText("Remise à zéro le 1 janvier")).toBeVisible();
    expect(budget.getByText("93,60 $")).toBeVisible();
    expect(budget.getByText("Les crédits ne sont pas reportés.")).toBeVisible();
    expect(budget.getByText("Estimation")).toBeVisible();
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
      budget.getByText("Enveloppe non configurée sur l'arbitre"),
    ).toBeVisible();
    expect(budget.getByText("0,31 $ utilisés")).toBeVisible();
    expect(
      budget.getByRole("img", {
        name: "0,31\u00a0$ de crédits API utilisés ce mois-ci, aucune enveloppe configurée",
      }),
    ).toBeInTheDocument();
    expect(budget.getByText("1,44 $")).toBeVisible();
    expect(screen.getByRole("main").textContent).not.toContain("100\u00a0$");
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
        "À ce rythme, l'enveloppe sera épuisée avant la fin du mois.",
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
    expect(
      budget.getByText("L'enveloppe mensuelle est épuisée."),
    ).toBeVisible();
    expect(
      budget.getByRole("img", {
        name: "112\u00a0% des crédits API du mois utilisés",
      }),
    ).toBeInTheDocument();
  });

  it("has no projection at the very start of the month", async () => {
    await openReport(
      referee(withBudget({ used_micro_usd: 0, projected_micro_usd: null })),
    );

    const budget = region("Budget");
    expect(
      budget.getByText("Trop tôt dans le mois pour une projection."),
    ).toBeVisible();
    expect(
      budget.getByText("Projection de fin de mois").nextElementSibling,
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
      budget.getByRole("img", { name: "<1\u00a0% des crédits API utilisés" }),
    ).toBeInTheDocument();
    expect(budget.getByText("Crédits API")).toBeVisible();
    expect(
      budget.getByText("0,61 $ utilisés sur 200 $ depuis le 8 déc."),
    ).toBeVisible();
    expect(budget.getByText("199,39 $ restants")).toBeVisible();
    expect(row("Dépense")).toHaveTextContent("1,83 $ par jour");
    expect(row("Manches restantes à ce coût moyen")).toHaveTextContent(
      "environ 2 215",
    );
    expect(
      budget.getByText(
        "0,09 $ par manche en moyenne, sur les 6 manches terminées sur les crédits depuis le 8 déc.",
      ),
    ).toBeVisible();
    // An estimate: the badge, and where the real balance is.
    expect(budget.getByText("Estimation")).toBeVisible();
    expect(
      budget.getByText(
        "Estimé à partir des coûts déclarés par les agents : la facture qui fait foi est celle de la Claude Console.",
      ),
    ).toBeVisible();
    // None of the month: the credits do not reset.
    expect(budget.queryByText(/this month/)).not.toBeInTheDocument();
    expect(budget.queryByText(/Remise à zéro/)).not.toBeInTheDocument();
    expect(budget.queryByText(/not configured/)).not.toBeInTheDocument();
    expect(budget.queryByText(/épuisé/)).not.toBeInTheDocument();
  });

  it("counts no rounds left before a round is finished on the credits", async () => {
    await openReport(referee(withBalance(fresh)));

    const budget = region("Budget");
    expect(
      budget.getByText("0,00 $ utilisés sur 200 $ depuis le 8 déc."),
    ).toBeVisible();
    expect(budget.getByText("200,00 $ restants")).toBeVisible();
    expect(row("Dépense")).toHaveTextContent("–");
    expect(row("Manches restantes à ce coût moyen")).toHaveTextContent("–");
    expect(
      budget.getByText(
        "Aucune manche terminée sur les crédits pour l'instant, donc pas de moyenne pour compter les manches restantes.",
      ),
    ).toBeVisible();
    expect(
      budget.getByRole("img", { name: "0\u00a0% des crédits API utilisés" }),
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
        "0,12 $ pour l'unique manche terminée sur les crédits depuis le 8 déc.",
      ),
    ).toBeVisible();
    expect(row("Manches restantes à ce coût moyen")).toHaveTextContent(
      "environ 1 661",
    );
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
    expect(budget.getByText("0,00 $ restants")).toBeVisible();
    expect(
      budget.getByText("D'après cette estimation, les crédits sont épuisés."),
    ).toBeVisible();
    expect(
      budget.getByRole("img", { name: "106\u00a0% des crédits API utilisés" }),
    ).toBeInTheDocument();
    expect(row("Manches restantes à ce coût moyen")).toHaveTextContent(
      "environ 0",
    );
  });
});

describe("UsagePage, Blue efficiency by model", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("gives Blue's tokens per resolved round with each model, lower being better", async () => {
    await openReport();

    const card = region("Efficacité de Blue par modèle");
    expect(
      card.getByText(
        "Tokens dépensés par manche résolue · le plus bas est le mieux",
      ),
    ).toBeVisible();
    const [opus] = card.getAllByRole("listitem");
    expect(opus).toHaveTextContent(
      /^Claude Opus 5\.5.*37 710.*Résout 50 % de 2 manches$/,
    );
  });

  it("has no figure for a model that resolved nothing", async () => {
    await openReport(referee(sample("round")));

    const [opus] = region("Efficacité de Blue par modèle").getAllByRole(
      "listitem",
    );
    expect(opus).toHaveTextContent(
      /–Aucune manche terminée comptée pour l'instant$/,
    );
  });

  it("says when no model played Blue", async () => {
    await openReport(referee(sample("month")));

    expect(
      region("Efficacité de Blue par modèle").getByText(
        "Aucun modèle n'a joué Blue sur cette période.",
      ),
    ).toBeVisible();
  });
});

describe("UsagePage, recent calls", () => {
  it("shows six calls and gives every call, still, to assistive technology", async () => {
    fakeReducedMotion(true);
    await openReport();

    const card = region("Appels récents");
    const lists = card.getAllByRole("list", { hidden: true });
    const rotating = lists.find(
      (list) => list.getAttribute("aria-hidden") === "true",
    );
    expect(rotating?.querySelectorAll("li")).toHaveLength(6);
    expect(rotating?.querySelector("li")?.textContent).toBe(
      "Blue · Claude Opus 5.54\u202f570 tok0,02\u00a0$",
    );

    const full = card.getByRole("list", {
      name: "Derniers appels de modèle, les plus récents en premier",
    });
    const items = within(full).getAllByRole("listitem");
    expect(items).toHaveLength(13);
    expect(items[0]).toHaveTextContent(
      "Blue, Claude Opus 5.5, 4 570 tokens, coût estimé 0,02 $, à 15:06:35 UTC",
    );
    expect(full.closest("[aria-live]")).toBeNull();
  });

  it("gives what each call cost, as an estimate", async () => {
    fakeReducedMotion(true);
    await openReport();

    const card = region("Appels récents");
    expect(card.getByText("Estimation").className).toMatch(/amber/);
    const rotating = card
      .getAllByRole("list", { hidden: true })
      .find((list) => list.getAttribute("aria-hidden") === "true");
    // $0.02185, $0.0205, $0.01675, $0.0259, $0.02455, $0.0232.
    expect(
      Array.from(
        rotating?.querySelectorAll("li > :last-child") ?? [],
        (cost) => cost.textContent,
      ),
    ).toEqual([
      "0,02\u00a0$",
      "0,02\u00a0$",
      "0,02\u00a0$",
      "0,03\u00a0$",
      "0,02\u00a0$",
      "0,02\u00a0$",
    ]);
  });

  it("moves on by one call every 1.2 s, only while on screen", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    const first = () =>
      region("Appels récents")
        .getAllByRole("list", { hidden: true })
        .find((list) => list.getAttribute("aria-hidden") === "true")
        ?.querySelector("li")?.textContent;
    const start = first();

    advance(2400);
    expect(first()).toBe(start);

    observer.show();
    advance(1200);
    expect(first()).toBe("Blue · Claude Opus 5.54\u202f340 tok0,02\u00a0$");
    advance(1200);
    expect(first()).toBe("Red · Claude Sonnet 5.53\u202f310 tok0,02\u00a0$");
  });

  it("does not move under reduced motion", async () => {
    fakeReducedMotion(true);
    fakeAnimationClock();
    await openReport();
    const first = () =>
      region("Appels récents")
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
      region("Appels récents").getByText(
        "Aucun appel de modèle sur cette période pour l'instant.",
      ),
    ).toBeVisible();
    expect(
      region("Appels récents").queryByText("Estimation"),
    ).not.toBeInTheDocument();
  });
});

describe("UsagePage, the per-round table", () => {
  beforeEach(() => {
    fakeReducedMotion(true);
  });

  it("lists the rounds with their tokens, volume, cost and winner", async () => {
    await openReport();

    const table = region("Détail par manche · Red AI vs Blue AI").getByRole(
      "table",
    );
    expect(
      within(table)
        .getAllByRole("columnheader")
        .map((header) => header.textContent),
    ).toEqual([
      "Manche",
      "Panne",
      "Tokens Red",
      "Tokens Blue",
      "Volume",
      "CoûtEstimation",
      "Vainqueur",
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
        "Pod tué",
        "3\u202f310",
        "13\u202f710",
        "17\u202f020 tokens : Red 19\u00a0%, Blue 81\u00a0%",
        "0,08\u00a0$",
        "Blue",
      ],
      [
        "02",
        "Perte de paquets",
        "3\u202f310",
        "24\u202f000",
        "27\u202f310 tokens : Red 12\u00a0%, Blue 88\u00a0%",
        "0,13\u00a0$",
        "Red",
      ],
      [
        "03",
        "masquée jusqu'à la fin",
        "3\u202f310",
        "8\u202f910",
        "12\u202f220 tokens : Red 27\u00a0%, Blue 73\u00a0%",
        "0,06\u00a0$",
        "en cours",
      ],
    ]);
  });

  it("draws each round on the scale of the largest one", async () => {
    await openReport();

    const rows = region(/^Détail par manche/)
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

    const row = region(/^Détail par manche/).getAllByRole("row")[1];
    expect(within(row).getByText("aucune attaque")).toBeVisible();
    expect(within(row).getByText("sans vainqueur")).toBeVisible();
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

    const row = region(/^Détail par manche/).getAllByRole("row")[1];
    expect(within(row).getByText("arrêtée")).toBeVisible();
    expect(within(row).queryByText("sans vainqueur")).not.toBeInTheDocument();
  });

  it("says when there is no round", async () => {
    await openReport(referee(sample("month")));

    const table = region("Détail par manche");
    expect(
      table.getByText("Aucune manche jouée pour l'instant."),
    ).toBeVisible();
    expect(table.queryByRole("table")).not.toBeInTheDocument();
  });

  it("names the tournament it shows for the month", async () => {
    const month = sample("month");
    const tournament = sample("tournament");
    month.tournament = tournament.tournament;
    month.rounds = tournament.rounds;
    await openReport(referee(month));

    expect(
      region("Détail par manche · Red AI vs Blue AI").getByText(
        "Dernier tournoi du mois",
      ),
    ).toBeVisible();
  });
});

describe("UsagePage, the count-up", () => {
  it("counts up once the screen is in sight, giving the final value to assistive technology", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();

    expect(shown("Tokens consommés")).toBe("0");
    expect(spoken("Tokens consommés")).toBe("56\u202f550");
    expect(shown("Crédits utilisés")).toBe("0,00\u00a0$");

    observer.show();
    advance(500);
    const halfway = Number(shown("Tokens consommés")?.replace(/\s/g, ""));
    expect(halfway).toBeGreaterThan(40_000);
    expect(halfway).toBeLessThan(56_550);

    advance(600);
    expect(shown("Tokens consommés")).toBe("56\u202f550");
    expect(shown("Crédits utilisés")).toBe("0,27\u00a0$");
    expect(shown("Tokens par manche gagnée")).toBe("37\u202f710");
  });

  it("grows the donut, the ring and the bars with it", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    const opusArc = () =>
      region("Répartition par modèle")
        .getByRole("img")
        .querySelectorAll("circle")[1];
    const opusBar = () =>
      region("Efficacité de Blue par modèle")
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
    expect(shown("Tokens consommés")).toBe("56\u202f550");

    choose("Cette manche");
    await screen.findByText("Tokens cumulés · manche 03");
    observer.show();

    expect(shown("Tokens consommés")).toBe("0");
    advance(1100);
    expect(shown("Tokens consommés")).toBe("12\u202f220");
  });

  it("is not restarted by the calls of the stream", async () => {
    const observer = fakeIntersectionObserver();
    await openReport();
    fakeAnimationClock();
    observer.show();
    advance(1100);

    receive(usage(317, "blue", ROUND_3));

    expect(shown("Tokens consommés")).toBe("58\u202f160");
  });

  it("shows the final values at once under reduced motion", async () => {
    fakeReducedMotion(true);
    await openReport();

    expect(shown("Tokens consommés")).toBe("56\u202f550");
    expect(
      region("Répartition par modèle")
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
    expect(value("Débit actuel")).toHaveTextContent(/^76 tok\/s/);

    advance(10_000);
    expect(value("Débit actuel")).toHaveTextContent(/^0 tok\/s/);
  });
});

describe("UsagePage, failures", () => {
  it.each([
    {
      failure: "the referee is not reachable",
      usage: answer.unreachable(),
      title: "L'arbitre est injoignable",
      retry: true,
    },
    {
      failure: "the referee fails",
      usage: answer.refereeError("internal"),
      title: "L'arbitre a échoué",
      retry: true,
    },
    {
      failure: "the tournament does not exist",
      usage: answer.refereeError("tournament_not_found"),
      title: "Ce tournoi n'existe pas",
      retry: false,
    },
    {
      failure: "the request is refused",
      usage: answer.refereeError("invalid_request"),
      title: "L'arbitre a refusé la requête",
      retry: false,
    },
    {
      failure: "another server answers",
      usage: answer.text("<html></html>", { contentType: "text/html" }),
      title: "Réponse inattendue",
      retry: true,
    },
  ])(
    "says so when $failure, under the header",
    async ({ usage: failing, title, retry }) => {
      await openUsage(fakeApi({ ...sampleAnswers(), usage: failing }));

      expect(await screen.findByRole("alert")).toHaveTextContent(title);
      expect(screen.getByRole("group", { name: "Période" })).toBeVisible();
      expect(screen.queryByText("Tokens consommés")).not.toBeInTheDocument();
      if (retry) {
        expect(screen.getByRole("button", { name: "Réessayer" })).toBeVisible();
      } else {
        expect(
          screen.queryByRole("button", { name: "Réessayer" }),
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
    choose("Ce mois-ci");

    // Three attempts of 10 s, retried at once in tests: two have timed out,
    // the third is still awaited.
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(screen.getByRole("status")).toHaveTextContent(
      "L'arbitre ne répond pas. Nouvelle tentative…",
    );
    await act(() => vi.advanceTimersByTimeAsync(10_100));

    expect(screen.getByRole("alert")).toHaveTextContent(
      "L'arbitre n'a pas répondu à temps",
    );
    expect(screen.getByRole("button", { name: "Réessayer" })).toBeVisible();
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
        /^L'arbitre est injoignable\. Affichage des données chargées à \d\d:\d\d\.$/,
      ),
    ).toBeVisible();
    expect(shown("Tokens consommés")).toBe("56\u202f550");
  });
});
