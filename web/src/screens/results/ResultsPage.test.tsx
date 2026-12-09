import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { answer, fakeApi, sampleAnswers } from "../../api/fakeApi.ts";
import { LIVE_POLL_MS } from "../../api/policy.ts";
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
 * The name of the tab of the running sample matchup. The hidden ", running"
 * is a block of its own for the name computation, which may add a space
 * before it.
 */
const RUNNING_TAB = /^Red AI vs Blue AI ?, running$/;

/** Lets the promises and the timers due now run, on a fake clock. */
async function settle() {
  for (let step = 0; step < 5; step += 1) {
    await act(() => vi.advanceTimersByTimeAsync(0));
  }
}
const panel = () => screen.getByRole("tabpanel");

/** The KPI cards: label, value as shown, value as spoken, sub line. */
function kpis() {
  const list = screen.getByRole("list", { name: "Key numbers" });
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
    name: "Resolved rounds by fault type",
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
    expect(document.title).toBe("Results · Chaos Arena");
  });

  it("titles the screen and names the series, its matchups and its rounds", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const title = screen.getByRole("heading", { level: 1, name: "Results" });
    expect(title.previousElementSibling).toHaveTextContent(
      "Series december-eval · 2 matchups · 4 of 22 rounds played",
    );
    expect(screen.getByText("Running")).toBeInTheDocument();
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
    ).toHaveTextContent("Series december-eval · 2 matchups · 22 rounds");
    expect(screen.queryByText("Running")).not.toBeInTheDocument();
  });

  it("says what is loading while the results are awaited", async () => {
    renderApp(resultsPath(SAMPLE_AI), {
      api: fakeApi({ results: answer.pending() }),
    });

    expect(await screen.findByRole("status")).toHaveTextContent(
      "Loading the results…",
    );
    expect(
      screen.getByRole("heading", { level: 1, name: "Results" }),
    ).toBeInTheDocument();
  });
});

describe("Results: when the results cannot be loaded", () => {
  it.each([
    [
      "an unreachable referee",
      answer.unreachable(),
      "The referee is not reachable",
      true,
    ],
    [
      "a failure of the referee",
      answer.refereeError("internal"),
      "The referee failed",
      true,
    ],
    [
      "an unknown tournament",
      answer.refereeError("tournament_not_found"),
      "This tournament does not exist",
      false,
    ],
    [
      "a malformed id",
      answer.refereeError("invalid_request"),
      "The referee refused the request",
      false,
    ],
    [
      "an answer that is not the referee's",
      answer.text("<html>Hello</html>", { contentType: "text/html" }),
      "Unexpected answer",
      true,
    ],
  ] as const)("says so for %s", async (_, given, title, retry) => {
    renderApp(resultsPath(SAMPLE_AI), { api: fakeApi({ results: given }) });

    expect(await screen.findByRole("alert")).toHaveTextContent(title);
    expect(screen.queryByRole("button", { name: "Try again" }) !== null).toBe(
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
      "The referee did not answer in time",
    );
  });
});

describe("Results: the tabs", () => {
  it("has one tab per matchup, in the order of the API, the requested one open", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    expect(
      screen.getByRole("tablist", { name: "Matchups" }),
    ).toBeInTheDocument();
    expect(tabs().map((tab) => tab.textContent)).toEqual([
      "Blue AI vs runbook",
      "Red AI vs Blue AI, running",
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
      "The main match: who gets the upper hand when both sides are AIs?",
    );
  });

  it("switches the panel on a click and writes the tab in the address", async () => {
    const user = userEvent.setup();
    const { router } = await openResults(resultsPath(SAMPLE_AI));

    await user.click(screen.getByRole("tab", { name: "Blue AI vs runbook" }));

    expect(
      screen.getByRole("tab", { name: "Blue AI vs runbook" }),
    ).toHaveAttribute("aria-selected", "true");
    expect(panel()).toHaveTextContent(
      "Does the AI on defence do better than a fixed-rule script?",
    );
    expect(router.state.location.pathname).toBe(resultsPath(SAMPLE_AI));
    expect(router.state.location.search).toBe(`?matchup=${SAMPLE_RUNBOOK}`);
    expect(router.state.historyAction).toBe("REPLACE");

    await user.click(screen.getByRole("tab", { name: /^Red AI vs Blue AI/ }));

    expect(router.state.location.search).toBe("");
  });

  it("opens the tab the address names, and the requested one for an unknown name", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(screen.getByRole("tab", { selected: true })).toHaveTextContent(
      "Blue AI vs runbook",
    );
  });

  it("falls back on the requested tournament for a matchup outside the series", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=elsewhere`);

    expect(screen.getByRole("tab", { selected: true })).toHaveTextContent(
      "Red AI vs Blue AI",
    );
  });

  it("moves between tabs with the arrow keys, Home and End", async () => {
    const user = userEvent.setup();
    await openResults(resultsPath(IDS.ai), threeMatchups());
    const selected = () => screen.getByRole("tab", { selected: true });

    await user.click(selected());
    await user.keyboard("{ArrowRight}");
    expect(selected()).toHaveTextContent("Blue AI vs runbook");
    expect(selected()).toHaveFocus();

    await user.keyboard("{End}");
    expect(selected()).toHaveTextContent("Red AI vs random");
    await user.keyboard("{ArrowRight}");
    expect(selected()).toHaveTextContent("Red AI vs Blue AI");
    await user.keyboard("{ArrowLeft}");
    expect(selected()).toHaveTextContent("Red AI vs random");
    await user.keyboard("{Home}");
    expect(selected()).toHaveTextContent("Red AI vs Blue AI");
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
      "Blue AI vs runbook",
    ]);
    expect(
      screen.getByRole("heading", { level: 1 }).previousElementSibling,
    ).toHaveTextContent("Runbook check · 1 matchup · 2 of 20 rounds played");
    // Nothing to compare with, and the tab says why: one series, no
    // advantage column.
    expect(panel()).toHaveTextContent(
      "No Red AI vs Blue AI matchup with the same Red model in this series yet: these are the runbook's numbers alone.",
    );
    expect(bars().legend).toEqual(["Blue runbook"]);
    expect(table("Blue AI vs runbook, fault by fault").headers).not.toContain(
      "Advantage",
    );
    expect(kpis().map((card) => card.label)).toEqual([
      "Final score",
      "Median detection",
      "Median MTTR",
      "Correct diagnoses",
    ]);
  });
});

/** `count` finished rounds of a tournament, all won by Blue. */
function wonByBlue(tournamentId: string, count: number) {
  return Array.from({ length: count }, (_, index) =>
    round(tournamentId, index + 1, "blue"),
  );
}

/** The three matchups of the evaluation, Red AI vs Blue AI requested. */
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
        label: "Score so far",
        value: "Blue 170 · Red 160",
        spoken: "Blue 170 · Red 160",
        sub: "1 of 2 rounds for Blue",
      },
      {
        label: "Median detection",
        value: "28 s",
        spoken: "28 s",
        sub: "after the attack started",
      },
      {
        label: "Median MTTR",
        value: "48 s",
        spoken: "48 s",
        sub: "until back to green",
      },
      {
        label: "Correct diagnoses",
        value: "50%",
        spoken: "50%",
        sub: "1 of 2 rounds · 3 attempts maximum",
      },
    ]);
  });

  it("compare Blue AI with the runbook on the runbook tab", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(kpis()).toEqual([
      {
        label: "Resolved rounds",
        value: "AI 50% · script 50%",
        spoken: "AI 50% · script 50%",
        sub: "out of 2 rounds each",
      },
      {
        label: "Median detection",
        value: "AI 28 s · script 12 s",
        spoken: "AI 28 s · script 12 s",
        sub: "the script detects faster",
      },
      {
        label: "Network faults resolved",
        value: "AI 0% · script –",
        spoken: "AI 0% · script no value",
        sub: "latency, packet loss, error responses",
      },
      {
        label: "Useless actions",
        value: "AI 1 · script 0",
        spoken: "AI 1 · script 0",
        sub: "over the finished rounds",
      },
    ]);
  });

  it("compare Red AI with random Red on the random tab", async () => {
    await openResults(
      `${resultsPath(IDS.ai)}?matchup=${IDS.random}`,
      threeMatchups(),
    );

    expect(kpis().map((card) => [card.label, card.value, card.sub])).toEqual([
      ["Points taken by Red", "AI 300 · random 120", "over 9 rounds each"],
      [
        "Undetected faults",
        "AI 2 · random 0",
        "not detected before the round ended",
      ],
      ["Red AI's favourite target", "tasks", "6 attacks of 9"],
      [
        "Attacks without effect",
        "AI 1 · random 4",
        "the fault did not degrade the target",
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
      ["Blue 0 · Red 0", "Blue 0 · Red 0", "no round finished yet"],
      ["–", "no value", "no finished round to measure yet"],
      ["–", "no value", "no finished round to measure yet"],
      ["–", "no value", "no finished round to measure yet"],
    ]);
  });
});

describe("Results: the bars", () => {
  it("pair Blue AI and the runbook for each fault type, each bar with its number", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    const { legend, rows } = bars();
    expect(legend).toEqual(["Blue AI", "Blue runbook"]);
    expect(rows).toHaveLength(8);
    expect(rows[0]).toEqual({
      values: ["100%", "50%"],
      widths: ["100%", "50%"],
      spoken:
        "Pod killed: Blue AI, 100% resolved, 1 of 1; Blue runbook, 50% resolved, 1 of 2.",
    });
    expect(rows[2]).toEqual({
      values: ["0%", "–"],
      widths: ["0%", "0%"],
      spoken:
        "Packet loss: Blue AI, 0% resolved, 0 of 1; Blue runbook, no round counted.",
    });
  });

  it("have one bar per fault type on a tab alone", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const { legend, rows } = bars();
    expect(legend).toEqual(["Blue AI"]);
    expect(rows[0]).toEqual({
      values: ["100%"],
      widths: ["100%"],
      spoken: "Pod killed: Blue AI, 100% resolved, 1 of 1.",
    });
  });

  it("change to the numbers of the new tab", async () => {
    const user = userEvent.setup();
    await openResults(resultsPath(IDS.ai), threeMatchups());
    const fill = () => bars().rows[1]?.widths;

    expect(fill()).toEqual(["25%"]);

    await user.click(screen.getByRole("tab", { name: "Red AI vs random" }));

    expect(fill()).toEqual(["100%", "25%"]);
    expect(bars().legend).toEqual(["Against random Red", "Against Red AI"]);
  });
});

describe("Results: the takeaways", () => {
  it("read facts from the numbers of the tab, and link to a round Blue lost", async () => {
    const user = userEvent.setup();
    const { router } = await openResults(
      `${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`,
    );
    const region = screen.getByRole("region", { name: "Key takeaways" });

    expect(region).toHaveTextContent(
      "Where the two resolution rates differ most, fault by fault.",
    );
    expect(
      within(region)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual([
      "Blue AI's largest lead: Pod killed, 1 of 1 resolved against 1 of 2 for the runbook.",
      "The runbook is ahead of Blue AI on no fault type.",
      "7 fault types were not played in both matchups.",
    ]);

    const replay = within(region).getByRole("link", {
      name: "Replay round 2, lost by Blue",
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
      within(screen.getByRole("region", { name: "Key takeaways" })).queryByRole(
        "link",
      ),
    ).not.toBeInTheDocument();
  });
});

describe("Results: the table", () => {
  it("lists every fault type with the numbers of series A", async () => {
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    const { headers, rows, spokenRows, element } = table(
      "Blue AI vs runbook, fault by fault",
    );
    expect(headers).toEqual([
      "Fault",
      "Resolved",
      "Median detection",
      "Correct diagnosis",
      "Median MTTR",
      "Advantage",
    ]);
    expect(rows).toHaveLength(8);
    expect(rows[0]).toEqual([
      "Pod killed",
      "1 / 1",
      "18 s",
      "100%",
      "0:48",
      "Blue AI",
    ]);
    expect(rows[2]).toEqual(["Packet loss", "0 / 1", "37 s", "0%", "–", "–"]);
    expect(rows[1]).toEqual(["Network latency", "–", "–", "–", "–", "–"]);
    expect(spokenRows[0]?.[1]).toBe("1 of 1");
    expect(spokenRows[2]?.slice(4)).toEqual(["no value", "no comparison"]);
    expect(
      within(element).getByRole("rowheader", { name: "Pod killed" }),
    ).toBeInTheDocument();
    expect(element).toHaveAccessibleDescription(
      "Blue AI's numbers. Advantage: the higher share of rounds resolved, Blue AI or the runbook; a dash when a fault type was not played in both matchups.",
    );
  });

  it("names the side ahead, a tie, or no comparison", async () => {
    await openResults(
      `${resultsPath(IDS.ai)}?matchup=${IDS.runbook}`,
      defenceSeries(),
    );

    const { rows, element } = table("Blue AI vs runbook, fault by fault");
    expect(rows.slice(0, 4).map((row) => row[5])).toEqual([
      "Blue AI",
      "Runbook",
      "Tie",
      "–",
    ]);
    const pill = (name: string) =>
      within(element).getByText(name, { selector: "span" }).className;
    expect(pill("Blue AI")).toMatch(/blue/);
    expect(pill("Runbook")).toMatch(/neutral/);
    expect(pill("Tie")).toMatch(/neutral/);
  });

  it("names Red AI or random Red on the random tab", async () => {
    await openResults(
      `${resultsPath(IDS.ai)}?matchup=${IDS.random}`,
      threeMatchups(),
    );

    const { rows, element } = table("Red AI vs random, fault by fault");
    expect(rows.slice(0, 2).map((row) => [row[1], row[5]])).toEqual([
      ["3 / 5", "Random"],
      ["4 / 4", "Red AI"],
    ]);
    expect(
      within(element).getByText("Red AI", { selector: "span" }).className,
    ).toMatch(/red/);
  });

  it("has no advantage column on a tab alone", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const { headers, rows } = table("Red AI vs Blue AI, fault by fault");
    expect(headers).not.toContain("Advantage");
    expect(rows[0]).toEqual(["Pod killed", "1 / 1", "18 s", "100%", "0:48"]);
  });

  it("can be scrolled from the keyboard when it is wider than the screen", async () => {
    await openResults(resultsPath(SAMPLE_AI));

    const scroller = screen.getByRole("region", {
      name: "Red AI vs Blue AI, fault by fault",
    });
    expect(scroller).toHaveAttribute("tabindex", "0");
    expect(scroller).toContainElement(screen.getByRole("table"));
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

    const note = within(panel()).getByText(/is still being played/);
    expect(note).toHaveTextContent(
      "Red AI vs Blue AI is still being played: 2 of 20 rounds finished. Its numbers count finished rounds only and refresh by themselves.",
    );
    expect(
      within(panel()).getByRole("link", { name: "Watch it live" }),
    ).toHaveAttribute("href", "/live");

    await act(() => vi.advanceTimersByTimeAsync(LIVE_POLL_MS));
    expect(api.requestsTo("results")).toHaveLength(2);
    await act(() => vi.advanceTimersByTimeAsync(LIVE_POLL_MS));
    expect(api.requestsTo("results")).toHaveLength(3);

    // Every matchup is over: the note goes, and so does the polling.
    expect(
      within(panel()).queryByText(/is still being played/),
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
      /^The referee is not reachable\. Showing what was loaded at \d\d:\d\d\.$/,
    );
    expect(screen.getByRole("tablist")).toBeInTheDocument();
  });

  it.each([
    [
      "the target did not come back to green",
      "Blue AI vs runbook was stopped after 7 of 20 rounds: the target did not come back to green",
    ],
    [null, "Blue AI vs runbook was stopped after 7 of 20 rounds."],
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
      within(panel()).queryByRole("link", { name: "Watch it live" }),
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
      await screen.findByRole("heading", { name: "No tournament yet" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Set up a match" }),
    ).toHaveAttribute("href", "/new-match");
    expect(screen.queryByRole("tablist")).not.toBeInTheDocument();
  });

  it("says so when the latest tournament cannot be found", async () => {
    renderApp("/results", { api: fakeApi({ usage: answer.unreachable() }) });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The referee is not reachable",
    );
  });

  it("says what it is looking for meanwhile", async () => {
    renderApp("/results", { api: fakeApi({ usage: answer.pending() }) });

    expect(await screen.findByRole("status")).toHaveTextContent(
      "Looking for the latest tournament…",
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
    expect(kpis()[0]?.value).toBe("AI 0% · script 0%");
    // A screen reader gets the final value at once.
    expect(kpis()[0]?.spoken).toBe("AI 50% · script 50%");

    advance(1_100);

    expect(bars().rows[0]?.widths).toEqual(["100%", "50%"]);
    expect(kpis()[0]?.value).toBe("AI 50% · script 50%");
  });

  it("eases the same bars to the numbers of the new tab and counts again", async () => {
    fakeReducedMotion(false);
    fakeAnimationClock();
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    await openResults(resultsPath(IDS.ai), threeMatchups());
    advance(1_100);
    const fillBefore = screen
      .getByRole("region", { name: "Resolved rounds by fault type" })
      .querySelector('div[data-series="a"]');

    await user.click(screen.getByRole("tab", { name: "Red AI vs random" }));

    const fillAfter = screen
      .getByRole("region", { name: "Resolved rounds by fault type" })
      .querySelector('div[data-series="a"]');
    // The same element: its width moves from the old value to the new one.
    expect(fillAfter).toBe(fillBefore);
    expect(bars().rows[0]?.widths[0]).toBe("60%");
    expect(kpis()[0]?.value).toBe("AI 0 · random 0");

    advance(1_100);

    expect(kpis()[0]?.value).toBe("AI 300 · random 120");
    // The bars of series B appeared with the tab and grew from zero.
    expect(bars().rows[0]?.widths).toEqual(["60%", "80%"]);
  });

  it("shows the final numbers at once under reduced motion", async () => {
    fakeAnimationClock();
    await openResults(`${resultsPath(SAMPLE_AI)}?matchup=${SAMPLE_RUNBOOK}`);

    expect(bars().rows[0]?.widths).toEqual(["100%", "50%"]);
    expect(kpis()[0]?.value).toBe("AI 50% · script 50%");
  });
});

describe("Results, a match that swaps roles", () => {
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

    const card = within(
      await screen.findByRole("region", { name: "Head to head" }),
    );
    expect(card.getByText("Winner: claude-opus-5-5")).toBeInTheDocument();
    const rows = card
      .getAllByRole("row")
      .map((row) =>
        Array.from(row.querySelectorAll("th, td"), (cell) => cell.textContent),
      );
    expect(rows).toEqual([
      ["Measure", "claude-sonnet-5-5", "claude-opus-5-5, winner"],
      ["Points", "65", "265"],
      ["Rounds won attacking", "0 / 10 of 1", "1 / 11 of 1"],
      ["Rounds won defending", "0 / 10 of 1", "1 / 11 of 1"],
      ["Detection median", "37 s", "18 s"],
      ["Recovery median", "–no value", "48 s"],
      ["Cost", "$0.15", "$0.12"],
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
    expect(
      await screen.findByText("Draw: neither model is ahead"),
    ).toBeInTheDocument();
  });

  it("shows no comparison for a match that does not swap roles", async () => {
    await openResults(resultsPath(SAMPLE_AI));
    expect(
      screen.queryByRole("region", { name: "Head to head" }),
    ).not.toBeInTheDocument();
  });
});
