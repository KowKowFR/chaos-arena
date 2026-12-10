import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { answer, fakeApi, sampleAnswers } from "../../api/fakeApi.ts";
import { LIVE_POLL_MS } from "../../api/policy.ts";
import { messages } from "../../i18n/index.ts";
import { formatUsd } from "../../ui/format.ts";
import { formatDuration } from "./format.ts";
import { fakeReducedMotion } from "../../motion/testing.ts";
import { resultsPath } from "../../routing/paths.ts";
import { renderApp } from "../../test/renderApp.tsx";
import { samples } from "../../types/generated/samples.ts";
import type { HeadToHead, TournamentResults } from "../../types/index.ts";
import {
  IDS,
  SAMPLE_AI,
  SAMPLE_LOST_ROUND,
  SAMPLE_RUNBOOK,
  finishedSampleResults,
  matchup,
  players,
  received,
  results,
  round,
  sampleResults,
  stats,
} from "./fixtures.ts";
// Loaded up front, so that the lazy route resolves at once on a fake clock.
import "./ResultsPage.tsx";

const [, , emptyReport] = samples.UsageReport;

/** Opens the Results screen in the real shell and waits for its tabs. */
async function openResults(
  path: string,
  given: TournamentResults | ReturnType<typeof answer.json> = sampleResults,
) {
  const api = fakeApi({
    ...sampleAnswers(),
    results: "type" in given ? given : answer.json(given),
  });
  const router = renderApp(path, { api });
  await screen.findByRole("tablist");
  return { api, router };
}

/** What is on screen in an animated text, without its stable label. */
function onScreen(element: Element | null | undefined): string | null {
  const shown = element?.querySelector('[aria-hidden="true"]');
  return shown ? shown.textContent : (element?.textContent ?? null);
}

/** What a screen reader reads of `element`: without the hidden parts. */
function spoken(element: Element): string {
  const copy = element.cloneNode(true) as Element;
  copy
    .querySelectorAll('[aria-hidden="true"]')
    .forEach((node) => node.remove());
  return copy.textContent ?? "";
}

const tabs = () => screen.getAllByRole("tab");

/**
 * The name of the tab of the running sample matchup. The hidden ", en cours"
 * is a block of its own for the name computation, which may add a space
 * before it.
 */
const RUNNING_TAB = /^Red IA contre Blue IA ?, en cours$/;

/** Lets the promises and the timers due now run, on a fake clock. */
async function settle() {
  for (let step = 0; step < 5; step += 1) {
    await act(() => vi.advanceTimersByTimeAsync(0));
  }
}
const panel = () => screen.getByRole("tabpanel");

/** The KPI cards: label, value as shown, value as spoken, sub line. */
function kpis() {
  const list = screen.getByRole("list", { name: "Chiffres clés" });
  return within(list)
    .getAllByRole("listitem")
    .map((card) => {
      const [label, value, sub] = Array.from(card.querySelectorAll("p"));
      return {
        label: label?.textContent,
        value: onScreen(value),
        spoken: value ? spoken(value) : null,
        sub: sub?.textContent,
      };
    });
}

/** The rows of the bars: values as shown, fill widths, sentence spoken. */
function bars() {
  const region = screen.getByRole("region", {
    name: "Manches résolues par type de panne",
  });
  const [legend, list] = within(region).getAllByRole("list");
  return {
    legend: within(legend!)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
    rows: within(list!)
      .getAllByRole("listitem")
      .map((row) => ({
        values: Array.from(
          row.querySelectorAll("span[data-series]"),
          (value) => value.textContent,
        ),
        widths: Array.from(
          row.querySelectorAll<HTMLElement>("div[data-series]"),
          (fill) => fill.style.width,
        ),
        spoken: spoken(row),
      })),
  };
}

/** The table of the tab: column headers and rows as shown and as spoken. */
function table(name: string) {
  const element = screen.getByRole("table", { name });
  const [head, ...body] = within(element).getAllByRole("row");
  return {
    element,
    headers: within(head!)
      .getAllByRole("columnheader")
      .map((header) => header.textContent),
    rows: body.map((row) => Array.from(row.children, (cell) => onScreen(cell))),
    spokenRows: body.map((row) =>
      Array.from(row.children, (cell) => spoken(cell)),
    ),
  };
}

/** A series of two: Blue AI and the runbook, with the given numbers. */
function defenceSeries(): TournamentResults {
  return results(IDS.ai, [
    matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      byFault: {
        pod_kill: stats(3, 4),
        network_latency: stats(1, 4),
        packet_loss: stats(2, 4),
        http_error: stats(1, 1),
      },
    }),
    matchup({
      id: IDS.runbook,
      red: players.redAi,
      blue: players.runbook,
      byFault: {
        pod_kill: stats(2, 4),
        network_latency: stats(3, 4),
        packet_loss: stats(1, 2),
      },
    }),
  ]);
}

beforeEach(() => {
  // Most tests read the final numbers: the animations have their own tests.
  fakeReducedMotion(true);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("Results: loading the results", () => {
  it("asks the referee for the results of the tournament of the address", async () => {
    const { api } = await openResults(resultsPath(SAMPLE_AI));

    expect(api.requests.map((request) => request.url)).toEqual([
      `/api/tournaments/${SAMPLE_AI}/results`,
    ]);
    expect(document.title).toBe("Résultats · Chaos Arena");
  });

  it("titles the screen and names the series, its matchups and its rounds", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const title = screen.getByRole("heading", { level: 1, name: "Résultats" });
    expect(title.previousElementSibling).toHaveTextContent(
      "Série december-eval · 2 confrontations · 4 manches jouées sur 22",
    );
    expect(screen.getByText("En cours")).toBeInTheDocument();
  });

  it("counts the rounds without 'played' once every matchup is over", async () => {
    const done = {
      ...finishedSampleResults,
      matchups: finishedSampleResults.matchups.map((one) => ({
        ...one,
        rounds_finished: one.tournament.config.rounds,
      })),
    };
    await openResults(resultsPath(SAMPLE_AI), done);

    expect(
      screen.getByRole("heading", { level: 1 }).previousElementSibling,
    ).toHaveTextContent("Série december-eval · 2 confrontations · 22 manches");
    expect(screen.queryByText("En cours")).not.toBeInTheDocument();
  });

  it("says what is loading while the results are awaited", async () => {
    renderApp(resultsPath(SAMPLE_AI), {
      api: fakeApi({ results: answer.pending() }),
    });

    expect(await screen.findByRole("status")).toHaveTextContent(
      "Chargement des résultats…",
    );
    expect(
      screen.getByRole("heading", { level: 1, name: "Résultats" }),
    ).toBeInTheDocument();
  });
});

describe("Results: when the results cannot be loaded", () => {
  it.each([
    [
      "an unreachable referee",
      answer.unreachable(),
      "L'arbitre est injoignable",
      true,
    ],
    [
      "a failure of the referee",
      answer.refereeError("internal"),
      "L'arbitre a échoué",
      true,
    ],
    [
      "an unknown tournament",
      answer.refereeError("tournament_not_found"),
      "Ce tournoi n'existe pas",
      false,
    ],
    [
      "a malformed id",
      answer.refereeError("invalid_request"),
      "L'arbitre a refusé la requête",
      false,
    ],
    [
      "an answer that is not the referee's",
      answer.text("<html>Hello</html>", { contentType: "text/html" }),
      "Réponse inattendue",
      true,
    ],
  ] as const)("says so for %s", async (_, given, title, retry) => {
    renderApp(resultsPath(SAMPLE_AI), { api: fakeApi({ results: given }) });

    expect(await screen.findByRole("alert")).toHaveTextContent(title);
    expect(screen.queryByRole("button", { name: "Réessayer" }) !== null).toBe(
      retry,
    );
    expect(screen.queryByRole("tablist")).not.toBeInTheDocument();
  });

  it("says so when the referee does not answer in time", async () => {
    vi.useFakeTimers();
    const api = fakeApi({ results: answer.pending() });
    renderApp(resultsPath(SAMPLE_AI), { api });
    await settle();
    expect(api.requests).toHaveLength(1);

    // Three attempts of 10 s each, without a wait between them in tests.
    await act(() => vi.advanceTimersByTimeAsync(31_000));

    expect(screen.getByRole("alert")).toHaveTextContent(
      "L'arbitre n'a pas répondu à temps",
    );
  });
});

describe("Results: the tabs", () => {
  it("has one tab per matchup, in the order of the API, the requested one open", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    expect(
      screen.getByRole("tablist", { name: "Confrontations" }),
    ).toBeInTheDocument();
    expect(tabs().map((tab) => tab.textContent)).toEqual([
      "Blue IA contre runbook",
      "Red IA contre Blue IA, en cours",
    ]);
    const open = screen.getByRole("tab", {
      name: RUNNING_TAB,
      selected: true,
    });
    expect(panel()).toHaveAccessibleName(RUNNING_TAB);
    expect(open).toHaveAttribute("aria-controls", panel().id);
    expect(open).toHaveAttribute("tabindex", "0");
    expect(tabs()[0]).toHaveAttribute("tabindex", "-1");
    expect(panel()).toHaveTextContent(
      "Le match principal : qui prend le dessus quand les deux camps sont des IA ?",
    );
  });

  it("switches the panel on a click and writes the tab in the address", async () => {
    const user = userEvent.setup();
    const { router } = await openResults(resultsPath(SAMPLE_AI));

    await user.click(
      screen.getByRole("tab", { name: "Blue IA contre runbook" }),
    );

    expect(
      screen.getByRole("tab", { name: "Blue IA contre runbook" }),
    ).toHaveAttribute("aria-selected", "true");
    expect(panel()).toHaveTextContent(
      "L'IA en défense fait-elle mieux qu'un script à règles fixes ?",
    );
    expect(router.state.location.pathname).toBe(resultsPath(SAMPLE_AI));
    expect(router.state.location.search).toBe(`?matchup=${SAMPLE_RUNBOOK}`);
    expect(router.state.historyAction).toBe("REPLACE");

    await user.click(
      screen.getByRole("tab", { name: /^Red IA contre Blue IA/ }),
    );

    expect(router.state.location.search).toBe("");
  });

  it("opens the tab the address names, and the requested one for an unknown name", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(screen.getByRole("tab", { selected: true })).toHaveTextContent(
      "Blue IA contre runbook",
    );
  });

  it("falls back on the requested tournament for a matchup outside the series", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=elsewhere`);

    expect(screen.getByRole("tab", { selected: true })).toHaveTextContent(
      "Red IA contre Blue IA",
    );
  });

  it("moves between tabs with the arrow keys, Home and End", async () => {
    const user = userEvent.setup();
    await openResults(resultsPath(IDS.ai), threeMatchups());
    const selected = () => screen.getByRole("tab", { selected: true });

    await user.click(selected());
    await user.keyboard("{ArrowRight}");
    expect(selected()).toHaveTextContent("Blue IA contre runbook");
    expect(selected()).toHaveFocus();

    await user.keyboard("{End}");
    expect(selected()).toHaveTextContent("Red IA contre aléatoire");
    await user.keyboard("{ArrowRight}");
    expect(selected()).toHaveTextContent("Red IA contre Blue IA");
    await user.keyboard("{ArrowLeft}");
    expect(selected()).toHaveTextContent("Red IA contre aléatoire");
    await user.keyboard("{Home}");
    expect(selected()).toHaveTextContent("Red IA contre Blue IA");
    expect(selected()).toHaveFocus();
  });

  it("shows a series of one matchup with its single tab", async () => {
    const alone = results(IDS.runbook, [
      matchup({
        id: IDS.runbook,
        red: players.redAi,
        blue: players.runbook,
        series: null,
        name: "Runbook check",
        byFault: { pod_kill: stats(1, 2) },
      }),
    ]);
    await openResults(resultsPath(IDS.runbook), alone);

    expect(tabs().map((tab) => tab.textContent)).toEqual([
      "Blue IA contre runbook",
    ]);
    expect(
      screen.getByRole("heading", { level: 1 }).previousElementSibling,
    ).toHaveTextContent(
      "Runbook check · 1 confrontation · 2 manches jouées sur 20",
    );
    // Nothing to compare with, and the tab says why: one series, no
    // advantage column.
    expect(panel()).toHaveTextContent(
      "Pas encore de confrontation Red IA contre Blue IA avec le même modèle Red dans cette série : voici les chiffres du runbook seul.",
    );
    expect(bars().legend).toEqual(["Blue runbook"]);
    expect(
      table("Blue IA contre runbook, panne par panne").headers,
    ).not.toContain("Avantage");
    expect(kpis().map((card) => card.label)).toEqual([
      "Score final",
      "Détection médiane",
      "MTTR médian",
      "Diagnostics corrects",
    ]);
  });
});

/** `count` finished rounds of a tournament, all won by Blue. */
function wonByBlue(tournamentId: string, count: number) {
  return Array.from({ length: count }, (_, index) =>
    round(tournamentId, index + 1, "blue"),
  );
}

/** The three matchups of the evaluation, Red IA contre Blue IA requested. */
function threeMatchups(): TournamentResults {
  return results(IDS.ai, [
    matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      byFault: {
        pod_kill: stats(4, 5, { detected: 5 }),
        network_latency: stats(1, 4, { detected: 2 }),
      },
      score: { red: 300, blue: 410 },
      rounds: wonByBlue(IDS.ai, 9),
      red_: {
        attacks_by_target: { tasks: 6, notifier: 3 },
        favourite_target: "tasks",
        ineffective_attacks: 1,
      },
    }),
    matchup({
      id: IDS.runbook,
      red: players.redAi,
      blue: players.runbook,
      byFault: { pod_kill: stats(5, 5), network_latency: stats(0, 4) },
    }),
    matchup({
      id: IDS.random,
      red: players.random,
      blue: players.blueAi,
      byFault: {
        pod_kill: stats(3, 5, { detected: 5 }),
        network_latency: stats(4, 4, { detected: 4 }),
      },
      score: { red: 120, blue: 520 },
      rounds: wonByBlue(IDS.random, 9),
      red_: { ineffective_attacks: 4 },
    }),
  ]);
}

describe("Results: the KPI cards", () => {
  it("show the score, the medians and the diagnoses of the main match", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    expect(kpis()).toEqual([
      {
        label: "Score actuel",
        value: "Blue 170 · Red 160",
        spoken: "Blue 170 · Red 160",
        sub: "1 manche sur 2 pour Blue",
      },
      {
        label: "Détection médiane",
        value: "28 s",
        spoken: "28 s",
        sub: "après le début de l'attaque",
      },
      {
        label: "MTTR médian",
        value: "48 s",
        spoken: "48 s",
        sub: "jusqu'au retour au vert",
      },
      {
        label: "Diagnostics corrects",
        value: "50\u00a0%",
        spoken: "50\u00a0%",
        sub: "1 manche sur 2 · 3 tentatives maximum",
      },
    ]);
  });

  it("compare Blue AI with the runbook on the runbook tab", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(kpis()).toEqual([
      {
        label: "Manches résolues",
        value: "IA 50\u00a0% · script 50\u00a0%",
        spoken: "IA 50\u00a0% · script 50\u00a0%",
        sub: "sur 2 manches chacun",
      },
      {
        label: "Détection médiane",
        value: "IA 28 s · script 12 s",
        spoken: "IA 28 s · script 12 s",
        sub: "le script détecte plus vite",
      },
      {
        label: "Pannes réseau résolues",
        value: "IA 0\u00a0% · script –",
        spoken: "IA 0\u00a0% · script aucune valeur",
        sub: "latence, perte de paquets, réponses en erreur",
      },
      {
        label: "Actions inutiles",
        value: "IA 1 · script 0",
        spoken: "IA 1 · script 0",
        sub: "sur les manches terminées",
      },
    ]);
  });

  it("compare Red AI with random Red on the random tab", async () => {
    await openResults(
      `${resultsPath(IDS.ai)}?matchup=${IDS.random}`,
      threeMatchups(),
    );

    expect(kpis().map((card) => [card.label, card.value, card.sub])).toEqual([
      ["Points pris par Red", "IA 300 · aléatoire 120", "sur 9 manches chacun"],
      [
        "Pannes non détectées",
        "IA 2 · aléatoire 0",
        "non détectées avant la fin de la manche",
      ],
      ["Cible préférée de Red IA", "tasks", "6 attaques sur 9"],
      [
        "Attaques sans effet",
        "IA 1 · aléatoire 4",
        "la panne n'a pas dégradé la cible",
      ],
    ]);
  });

  it("show dashes, never zeros, before a round is counted", async () => {
    const fresh = results(IDS.ai, [
      matchup({
        id: IDS.ai,
        red: players.redAi,
        blue: players.blueAi,
        status: "running",
      }),
    ]);
    await openResults(resultsPath(IDS.ai), fresh);

    expect(kpis().map((card) => [card.value, card.spoken, card.sub])).toEqual([
      [
        "Blue 0 · Red 0",
        "Blue 0 · Red 0",
        "aucune manche terminée pour l'instant",
      ],
      ["–", "aucune valeur", "aucune manche terminée à mesurer pour l'instant"],
      ["–", "aucune valeur", "aucune manche terminée à mesurer pour l'instant"],
      ["–", "aucune valeur", "aucune manche terminée à mesurer pour l'instant"],
    ]);
  });
});

describe("Results: the bars", () => {
  it("pair Blue AI and the runbook for each fault type, each bar with its number", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    const { legend, rows } = bars();
    expect(legend).toEqual(["Blue IA", "Blue runbook"]);
    expect(rows).toHaveLength(8);
    expect(rows[0]).toEqual({
      values: ["100\u00a0%", "50\u00a0%"],
      widths: ["100%", "50%"],
      spoken:
        "Pod tué : Blue IA, 100\u00a0% de résolution, 1 sur 1 ; Blue runbook, 50\u00a0% de résolution, 1 sur 2.",
    });
    expect(rows[2]).toEqual({
      values: ["0\u00a0%", "–"],
      widths: ["0%", "0%"],
      spoken:
        "Perte de paquets : Blue IA, 0\u00a0% de résolution, 0 sur 1 ; Blue runbook, aucune manche comptée.",
    });
  });

  it("have one bar per fault type on a tab alone", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const { legend, rows } = bars();
    expect(legend).toEqual(["Blue IA"]);
    expect(rows[0]).toEqual({
      values: ["100\u00a0%"],
      widths: ["100%"],
      spoken: "Pod tué : Blue IA, 100\u00a0% de résolution, 1 sur 1.",
    });
  });

  it("change to the numbers of the new tab", async () => {
    const user = userEvent.setup();
    await openResults(resultsPath(IDS.ai), threeMatchups());
    const fill = () => bars().rows[1]?.widths;

    expect(fill()).toEqual(["25%"]);

    await user.click(
      screen.getByRole("tab", { name: "Red IA contre aléatoire" }),
    );

    expect(fill()).toEqual(["100%", "25%"]);
    expect(bars().legend).toEqual(["Face au Red aléatoire", "Face à Red IA"]);
  });
});

describe("Results: the takeaways", () => {
  it("read facts from the numbers of the tab, and link to a round Blue lost", async () => {
    const user = userEvent.setup();
    const { router } = await openResults(
      `${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`,
    );
    const region = screen.getByRole("region", { name: "À retenir" });

    expect(region).toHaveTextContent(
      "Là où les deux taux de résolution diffèrent le plus, panne par panne.",
    );
    expect(
      within(region)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual([
      "Plus grande avance de Blue IA : Pod tué, 1 sur 1 résolues contre 1 sur 2 pour le runbook.",
      "Le runbook ne devance Blue IA sur aucun type de panne.",
      "7 types de pannes n'ont pas été joués dans les deux confrontations.",
    ]);

    const replay = within(region).getByRole("link", {
      name: "Revoir la manche 2, perdue par Blue",
    });
    expect(replay).toHaveAttribute("href", `/replay/${SAMPLE_LOST_ROUND}`);
    await user.click(replay);
    await waitFor(() =>
      expect(router.state.location.pathname).toBe(
        `/replay/${SAMPLE_LOST_ROUND}`,
      ),
    );
  });

  it("offer no replay while Blue has lost no round", async () => {
    await openResults(resultsPath(IDS.ai), threeMatchups());

    expect(
      within(screen.getByRole("region", { name: "À retenir" })).queryByRole(
        "link",
      ),
    ).not.toBeInTheDocument();
  });
});

describe("Results: the table", () => {
  it("lists every fault type with the numbers of series A", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    const { headers, rows, spokenRows, element } = table(
      "Blue IA contre runbook, panne par panne",
    );
    expect(headers).toEqual([
      "Panne",
      "Résolues",
      "Détection médiane",
      "Diagnostic correct",
      "MTTR médian",
      "Avantage",
    ]);
    expect(rows).toHaveLength(8);
    expect(rows[0]).toEqual([
      "Pod tué",
      "1 / 1",
      "18 s",
      "100\u00a0%",
      "0:48",
      "Blue IA",
    ]);
    expect(rows[2]).toEqual([
      "Perte de paquets",
      "0 / 1",
      "37 s",
      "0\u00a0%",
      "–",
      "–",
    ]);
    expect(rows[1]).toEqual(["Latence réseau", "–", "–", "–", "–", "–"]);
    expect(spokenRows[0]?.[1]).toBe("1 sur 1");
    expect(spokenRows[2]?.slice(4)).toEqual([
      "aucune valeur",
      "pas de comparaison",
    ]);
    expect(
      within(element).getByRole("rowheader", { name: "Pod tué" }),
    ).toBeInTheDocument();
    expect(element).toHaveAccessibleDescription(
      "Les chiffres de Blue IA. Avantage : la plus forte part de manches résolues, Blue IA ou le runbook ; un tiret quand un type de panne n'a pas été joué dans les deux confrontations.",
    );
  });

  it("names the side ahead, a tie, or no comparison", async () => {
    await openResults(
      `${resultsPath(IDS.ai)}?matchup=${IDS.runbook}`,
      defenceSeries(),
    );

    const { rows, element } = table("Blue IA contre runbook, panne par panne");
    expect(rows.slice(0, 4).map((row) => row[5])).toEqual([
      "Blue IA",
      "Runbook",
      "Égalité",
      "–",
    ]);
    const pill = (name: string) =>
      within(element).getByText(name, { selector: "span" }).className;
    expect(pill("Blue IA")).toMatch(/blue/);
    expect(pill("Runbook")).toMatch(/neutral/);
    expect(pill("Égalité")).toMatch(/neutral/);
  });

  it("names Red AI or random Red on the random tab", async () => {
    await openResults(
      `${resultsPath(IDS.ai)}?matchup=${IDS.random}`,
      threeMatchups(),
    );

    const { rows, element } = table("Red IA contre aléatoire, panne par panne");
    expect(rows.slice(0, 2).map((row) => [row[1], row[5]])).toEqual([
      ["3 / 5", "Aléatoire"],
      ["4 / 4", "Red IA"],
    ]);
    expect(
      within(element).getByText("Red IA", { selector: "span" }).className,
    ).toMatch(/red/);
  });

  it("has no advantage column on a tab alone", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const { headers, rows } = table("Red IA contre Blue IA, panne par panne");
    expect(headers).not.toContain("Avantage");
    expect(rows[0]).toEqual(["Pod tué", "1 / 1", "18 s", "100\u00a0%", "0:48"]);
  });

  it("can be scrolled from the keyboard when it is wider than the screen", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const scroller = screen.getByRole("region", {
      name: "Red IA contre Blue IA, panne par panne",
    });
    expect(scroller).toHaveAttribute("tabindex", "0");
    expect(scroller).toContainElement(
      screen.getByRole("table", {
        name: "Red IA contre Blue IA, panne par panne",
      }),
    );
  });
});

describe("Results: a matchup that is not finished", () => {
  it("says the matchup is still being played, links to Live, and keeps refreshing", async () => {
    vi.useFakeTimers();
    const api = fakeApi({
      results: [
        answer.json(sampleResults),
        answer.json(sampleResults),
        answer.json(finishedSampleResults),
      ],
    });
    renderApp(resultsPath(SAMPLE_AI), { api });
    await settle();

    const note = within(panel()).getByText(/est encore en cours/);
    expect(note).toHaveTextContent(
      "Red IA contre Blue IA est encore en cours : 2 manches terminées sur 20. Ses chiffres ne comptent que les manches terminées et se mettent à jour d'eux-mêmes.",
    );
    expect(
      within(panel()).getByRole("link", { name: "Suivre en direct" }),
    ).toHaveAttribute("href", "/live");

    await act(() => vi.advanceTimersByTimeAsync(LIVE_POLL_MS));
    expect(api.requestsTo("results")).toHaveLength(2);
    await act(() => vi.advanceTimersByTimeAsync(LIVE_POLL_MS));
    expect(api.requestsTo("results")).toHaveLength(3);

    // Every matchup is over: the note goes, and so does the polling.
    expect(
      within(panel()).queryByText(/est encore en cours/),
    ).not.toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(LIVE_POLL_MS * 3));
    expect(api.requestsTo("results")).toHaveLength(3);
  });

  it("keeps the numbers on screen when a refresh fails, and says since when", async () => {
    vi.useFakeTimers();
    const api = fakeApi({
      results: [answer.json(sampleResults), answer.unreachable()],
    });
    renderApp(resultsPath(SAMPLE_AI), { api });
    await settle();

    // The failed refresh is tried twice more, without a wait in tests.
    await act(() => vi.advanceTimersByTimeAsync(LIVE_POLL_MS + 100));

    expect(api.requestsTo("results")).toHaveLength(4);
    expect(screen.getByRole("status")).toHaveTextContent(
      /^L'arbitre est injoignable\. Affichage des données chargées à \d\d:\d\d\.$/,
    );
    expect(screen.getByRole("tablist")).toBeInTheDocument();
  });

  it.each([
    [
      "the target did not come back to green",
      "Blue IA contre runbook a été arrêtée après 7 manches sur 20 : the target did not come back to green",
    ],
    [null, "Blue IA contre runbook a été arrêtée après 7 manches sur 20."],
  ])("says a matchup was stopped early, and why: %s", async (reason, note) => {
    const stopped = results(IDS.runbook, [
      matchup({ id: IDS.ai, red: players.redAi, blue: players.blueAi }),
      matchup({
        id: IDS.runbook,
        red: players.redAi,
        blue: players.runbook,
        status: "stopped",
        stopReason: reason,
        roundsFinished: 7,
      }),
    ]);
    await openResults(resultsPath(IDS.runbook), stopped);

    expect(panel()).toHaveTextContent(note);
    expect(
      within(panel()).queryByRole("link", { name: "Suivre en direct" }),
    ).not.toBeInTheDocument();
  });
});

describe("Results: without a tournament id", () => {
  it("opens the results of the latest tournament", async () => {
    const api = fakeApi(sampleAnswers());
    const router = renderApp("/results", { api });

    expect(await screen.findByRole("tablist")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe(resultsPath(SAMPLE_AI));
    expect(router.state.historyAction).toBe("REPLACE");
    expect(api.requests.map((request) => request.url)).toEqual([
      "/api/usage?period=tournament",
      `/api/tournaments/${SAMPLE_AI}/results`,
    ]);
  });

  it("says there is no tournament yet, and links to the New match screen", async () => {
    renderApp("/results", {
      api: fakeApi({ usage: answer.json(received(emptyReport)) }),
    });

    expect(
      await screen.findByRole("heading", {
        name: "Aucun tournoi pour l'instant",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Préparer un match" }),
    ).toHaveAttribute("href", "/new-match");
    expect(screen.queryByRole("tablist")).not.toBeInTheDocument();
  });

  it("says so when the latest tournament cannot be found", async () => {
    renderApp("/results", { api: fakeApi({ usage: answer.unreachable() }) });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "L'arbitre est injoignable",
    );
  });

  it("says what it is looking for meanwhile", async () => {
    renderApp("/results", { api: fakeApi({ usage: answer.pending() }) });

    expect(await screen.findByRole("status")).toHaveTextContent(
      "Recherche du dernier tournoi…",
    );
  });
});

describe("Results: motion", () => {
  /**
   * Fakes what the animations run on (animation frames and the clock) and
   * leaves `setTimeout` alone: Testing Library waits on it in `findBy*`.
   */
  function fakeAnimationClock() {
    vi.useFakeTimers({
      toFake: [
        "requestAnimationFrame",
        "cancelAnimationFrame",
        "performance",
        "Date",
      ],
    });
  }

  /** Lets `ms` of animation time pass, one frame at a time. */
  function advance(ms: number) {
    for (let elapsed = 0; elapsed < ms; elapsed += 16) {
      act(() => vi.advanceTimersByTime(16));
    }
  }

  it("grows the bars from zero and counts the KPIs up from zero", async () => {
    fakeReducedMotion(false);
    fakeAnimationClock();
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(bars().rows[0]?.widths).toEqual(["0%", "0%"]);
    expect(kpis()[0]?.value).toBe("IA 0\u00a0% · script 0\u00a0%");
    // A screen reader gets the final value at once.
    expect(kpis()[0]?.spoken).toBe("IA 50\u00a0% · script 50\u00a0%");

    advance(1_100);

    expect(bars().rows[0]?.widths).toEqual(["100%", "50%"]);
    expect(kpis()[0]?.value).toBe("IA 50\u00a0% · script 50\u00a0%");
  });

  it("eases the same bars to the numbers of the new tab and counts again", async () => {
    fakeReducedMotion(false);
    fakeAnimationClock();
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    await openResults(resultsPath(IDS.ai), threeMatchups());
    advance(1_100);
    const fillBefore = screen
      .getByRole("region", { name: "Manches résolues par type de panne" })
      .querySelector('div[data-series="a"]');

    await user.click(
      screen.getByRole("tab", { name: "Red IA contre aléatoire" }),
    );

    const fillAfter = screen
      .getByRole("region", { name: "Manches résolues par type de panne" })
      .querySelector('div[data-series="a"]');
    // The same element: its width moves from the old value to the new one.
    expect(fillAfter).toBe(fillBefore);
    expect(bars().rows[0]?.widths[0]).toBe("60%");
    expect(kpis()[0]?.value).toBe("IA 0 · aléatoire 0");

    advance(1_100);

    expect(kpis()[0]?.value).toBe("IA 300 · aléatoire 120");
    // The bars of series B appeared with the tab and grew from zero.
    expect(bars().rows[0]?.widths).toEqual(["60%", "80%"]);
  });

  it("shows the final numbers at once under reduced motion", async () => {
    fakeAnimationClock();
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(bars().rows[0]?.widths).toEqual(["100%", "50%"]);
    expect(kpis()[0]?.value).toBe("IA 50\u00a0% · script 50\u00a0%");
  });
});

describe("Results, a match that swaps roles", () => {
  const H2H = messages.results.headToHead;
  const compared = received<HeadToHead>(samples.HeadToHead[0]);
  const swapping = results(IDS.ai, [
    matchup({
      id: IDS.ai,
      red: players.redAi,
      blue: players.blueAi,
      series: null,
      configRounds: 4,
      alternateRoles: true,
      headToHead: compared,
    }),
  ]);

  it("compares the two models head to head and names the winner", async () => {
    await openResults(resultsPath(IDS.ai), swapping);

    const card = within(await screen.findByRole("region", { name: H2H.title }));
    expect(card.getByText(H2H.winner("claude-opus-5-5"))).toBeInTheDocument();
    const rows = card
      .getAllByRole("row")
      .map((row) =>
        Array.from(row.querySelectorAll("th, td"), (cell) => cell.textContent),
      );
    const won = (count: number, of: number) =>
      `${H2H.count(count, of)}${H2H.countSpoken(count, of)}`;
    const none = `${messages.results.none}${messages.results.noneSpoken}`;
    expect(rows).toEqual([
      [H2H.metric, "claude-sonnet-5-5", `claude-opus-5-5${H2H.winnerSpoken}`],
      [H2H.rows.points, "65", "265"],
      [H2H.rows.wonAttacking, won(0, 1), won(1, 1)],
      [H2H.rows.wonDefending, won(0, 1), won(1, 1)],
      [H2H.rows.detection, formatDuration(37_000), formatDuration(18_000)],
      [H2H.rows.recovery, none, formatDuration(48_000)],
      [H2H.rows.combined, "0", "0"],
      [H2H.rows.cost, formatUsd(149_500), formatUsd(124_650)],
    ]);
  });

  it("says when neither model is ahead", async () => {
    await openResults(
      resultsPath(IDS.ai),
      results(IDS.ai, [
        {
          ...swapping.matchups[0]!,
          head_to_head: { ...compared, winner: null },
        },
      ]),
    );
    expect(await screen.findByText(H2H.draw)).toBeInTheDocument();
  });

  it("shows no comparison for a match that does not swap roles", async () => {
    await openResults(resultsPath(SAMPLE_AI));
    expect(
      screen.queryByRole("region", { name: H2H.title }),
    ).not.toBeInTheDocument();
  });
});

describe("Results: the rounds", () => {
  it("lists every round of the matchup on screen, each linking to its replay", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const table = screen.getByRole("table", { name: "Manches" });
    const links = within(table).getAllByRole("link");
    expect(links.length).toBeGreaterThan(0);
    expect(links[0]).toHaveAccessibleName(/^Revoir la manche \d+$/);
    expect(links[0]?.getAttribute("href")).toMatch(/^\/replay\//);
  });
});

describe("Results: the standings of the series", () => {
  it("shows the attackers and the defenders ranked", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const section = screen.getByRole("region", { name: "Classement" });
    expect(
      within(section).getByRole("heading", { name: "Meilleur en attaque" }),
    ).toBeInTheDocument();
    expect(
      within(section).getByRole("heading", { name: "Meilleur en défense" }),
    ).toBeInTheDocument();
  });
});
