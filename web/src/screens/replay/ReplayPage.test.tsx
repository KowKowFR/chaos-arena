import {
  act,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { answer, fakeApi, type Answer } from "../../api/fakeApi.ts";
import { messages } from "../../i18n/index.ts";
import { READ_TIMEOUT_MS } from "../../api/http.ts";
import { LIVE_POLL_MS } from "../../api/policy.ts";
import { fakeReducedMotion, hidePage, showPage } from "../../motion/testing.ts";
import { paths, replayPath, resultsPath } from "../../routing/paths.ts";
import { renderApp } from "../../test/renderApp.tsx";
import type { RoundLog, RoundOutcome, Side } from "../../types/index.ts";
import {
  LOST,
  ROUND_ID,
  RUNNING,
  TOURNAMENT_ID,
  attackStep,
  callStep,
  endedLog,
  finishedStep,
  logOf,
} from "./fixtures.ts";
import { PLAY_INTERVAL_MS } from "./player.ts";
import playerStyles from "./Player.module.css";
import { URL_DELAY_MS } from "./useReplayPlayer.ts";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  showPage();
});

/**
 * How long a test waits for the screen to open: its code loads on demand,
 * which takes longer than the usual second on a busy machine.
 */
const OPEN = { timeout: 5_000 };

/** The technical view, where the step player is. */
const TECHNICAL = "?vue=technique";

/** Opens the replay of `log`, `search` after its path, once it is loaded. */
async function openReplay(log: RoundLog = LOST, search = "") {
  const api = fakeApi({ log: answer.json(log) });
  const query =
    search === "" ? TECHNICAL : `${TECHNICAL}&${search.replace(/^\?/, "")}`;
  const router = renderApp(`${replayPath(log.summary.round.id)}${query}`, {
    api,
  });
  await screen.findByRole("region", { name: "Lecture de la manche" }, OPEN);
  return { api, router };
}

/** Opens the replay of `ROUND_ID`, the referee answering `given`. */
async function openWith(given: Answer) {
  const api = fakeApi({ log: given });
  const router = renderApp(`${replayPath(ROUND_ID)}${TECHNICAL}`, { api });
  await screen.findByRole("heading", { level: 1, name: "Replay" }, OPEN);
  return { api, router };
}

const title = () => screen.getByRole("heading", { level: 1 });
const player = () =>
  screen.getByRole("region", { name: "Lecture de la manche" });
const button = (name: string) => within(player()).getByRole("button", { name });
const playButton = () => button("Lecture");
const stepList = () =>
  within(player()).getByRole("list", { name: "Étapes de la manche" });
const pills = () => within(stepList()).getAllByRole("button");
const pillNames = () =>
  pills().map((pill) => pill.getAttribute("aria-label") ?? "");
const currentPills = () =>
  pills().filter((pill) => pill.getAttribute("aria-current") === "step");
/** "Étape 3 sur 6", as the player prints it. */
const counter = () =>
  within(player()).getByText(
    (_, element) =>
      element?.tagName === "SPAN" &&
      /^Étape \d+ sur \d+$/.test(element.textContent ?? ""),
  ).textContent;
const announced = () => within(player()).getByRole("status").textContent;
/** The step card: the region titled by the step, before the side cards. */
const stepCard = () => {
  const [heading] = screen.getAllByRole("heading", { level: 2 });
  const card = heading?.closest("section");
  if (!card) {
    throw new Error("no step card");
  }
  return card;
};
const stepTitle = () =>
  within(stepCard()).getByRole("heading", { level: 2 }).textContent;
/** The call and the result of the code panel, as text. */
const panel = () =>
  Array.from(stepCard().querySelectorAll("pre"), (pre) => pre.textContent);
const points = () =>
  within(screen.getByRole("region", { name: "Points à cette étape" }))
    .getAllByRole("listitem")
    .map((item) => [
      item.textContent,
      item.querySelector<HTMLElement>('[aria-hidden="true"] > div')?.style
        .width,
    ]);
const analysis = () => screen.getByRole("region", { name: "Analyse" });

/** Runs the clock of fake timers by `ms`, and what it sets off. */
async function advance(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
}

/** Between a side and the model that played it, in the points card. */
const PLAYED_BY = messages.replay.points.playedBy;
const BASELINE = messages.replay.points.baseline;

const LOST_PILLS = [
  "01:04, Red : Attaque · Perte de paquets sur notifier",
  "01:41, Blue : Requête Prometheus",
  "02:32, Blue : Redémarrage · tasks",
  "03:10, Blue : Diagnostic 1 · Perte de paquets sur tasks",
  "05:20, Blue : Diagnostic 2 · Latence réseau sur tasks",
  "06:04, Arbitre : Manche terminée · Pas de diagnostic correct à temps",
];

describe("ReplayPage, a finished round", () => {
  it("loads the log of the round in the URL", async () => {
    const { api } = await openReplay();

    expect(api.requests.map((request) => request.url)).toEqual([
      `/api/rounds/${ROUND_ID}/log`,
    ]);
  });

  it("titles the round by how it ended, with the winner and the fault", async () => {
    await openReplay();

    expect(title()).toHaveTextContent("Pourquoi Blue a perdu cette manche");
    expect(screen.getByText("Replay · Manche 02")).toBeInTheDocument();
    expect(screen.getByText("Gagnée par Red")).toBeInTheDocument();
    expect(screen.getByText("Perte de paquets · notifier")).toBeInTheDocument();
    expect(document.title).toBe("Replay · Chaos Arena");
  });

  it("links back to the results of the tournament of the round", async () => {
    await openReplay();

    expect(
      screen.getByRole("link", { name: "Résultats du tournoi" }),
    ).toHaveAttribute("href", resultsPath(TOURNAMENT_ID));
  });

  it("opens paused on the first step of six", async () => {
    await openReplay();

    expect(counter()).toBe("Étape 1 sur 6");
    expect(player()).toHaveTextContent("01:04 / 10:00");
    expect(player()).toHaveTextContent("Chrono de la manche 01:04 sur 10:00");
    expect(playButton()).toHaveAttribute("aria-pressed", "false");
    expect(button("Étape précédente")).toHaveAttribute("aria-disabled", "true");
    expect(button("Étape suivante")).not.toHaveAttribute("aria-disabled");
  });

  it("lists the steps, each named by its time, its actor and its title", async () => {
    await openReplay();

    expect(pills().map((pill) => pill.textContent)).toEqual([
      "01:04",
      "01:41",
      "02:32",
      "03:10",
      "05:20",
      "06:04",
    ]);
    expect(pillNames()).toEqual(LOST_PILLS);
    expect(currentPills()).toEqual([pills()[0]]);
  });

  it("shows Red's attack, its reasoning and what it sent", async () => {
    await openReplay();

    const card = within(stepCard());
    expect(card.getByText("Red")).toBeInTheDocument();
    expect(card.getByText("Appliquée")).toBeInTheDocument();
    expect(stepTitle()).toBe("Attaque · Perte de paquets sur notifier");
    expect(
      card.getByText(
        "Blue often blames the wrong service. I aim between two services.",
      ),
    ).toBeInTheDocument();
    expect(card.getByText("Attaque envoyée à l'arbitre")).toBeInTheDocument();
    expect(panel()).toEqual([
      "attaque type=packet_loss target=notifier intensity=30pourquoi : Blue often blames the wrong service.",
      "Résultat : acceptée et appliquée",
    ]);
  });

  it("shows every kind of step, one after the other", async () => {
    await openReplay();
    const next = () => fireEvent.click(button("Étape suivante"));

    next();
    expect(counter()).toBe("Étape 2 sur 6");
    expect(stepTitle()).toBe("Requête Prometheus");
    expect(within(stepCard()).getByText("Autorisé")).toBeInTheDocument();
    expect(
      within(stepCard()).getByText("Appel envoyé à l'arbitre"),
    ).toBeInTheDocument();
    expect(panel()).toEqual([
      "promql sum by (service) (rate(http_errors[30s]))",
      "Résultat : gateway 4.1 %   tasks 6.8 %",
    ]);

    next();
    expect(stepTitle()).toBe("Redémarrage · tasks");
    expect(within(stepCard()).getByText("Action inutile")).toBeInTheDocument();
    expect(panel()).toEqual([
      "action restart tasks",
      "Résultat : restarted; error rate unchanged",
    ]);

    next();
    expect(stepTitle()).toBe("Diagnostic 1 · Perte de paquets sur tasks");
    expect(
      within(stepCard()).getByText("Diagnostic partiel"),
    ).toBeInTheDocument();
    expect(panel()).toEqual([
      "declare declare(service=tasks, kind=packet_loss)",
      "Résultat : partiel : Perte de paquets sur tasks · tentative 1 · 2 tentatives restantespartial: right kind, wrong service",
    ]);

    next();
    expect(stepTitle()).toBe("Diagnostic 2 · Latence réseau sur tasks");
    expect(within(stepCard()).getByText("Diagnostic faux")).toBeInTheDocument();

    next();
    expect(counter()).toBe("Étape 6 sur 6");
    expect(stepTitle()).toBe(
      "Manche terminée · Pas de diagnostic correct à temps",
    );
    expect(within(stepCard()).getByText("Arbitre")).toBeInTheDocument();
    expect(within(stepCard()).getByText("Perdue par Blue")).toBeInTheDocument();
    expect(
      within(stepCard()).getByText(
        "Le temps s'est écoulé avant que Blue ne rende un diagnostic correct. Le corrigé de Red : Perte de paquets sur notifier.",
      ),
    ).toBeInTheDocument();
    // The end of the round is no call: no code panel.
    expect(panel()).toEqual([]);
    expect(button("Étape suivante")).toHaveAttribute("aria-disabled", "true");
  });

  it("shows the analysis of the round, the fix last", async () => {
    await openReplay();

    const paragraphs = within(analysis()).getAllByText(/./, { selector: "p" });
    expect(paragraphs.map((paragraph) => paragraph.textContent)).toEqual([
      "Blue saw the errors of tasks and blamed it twice. The fault was on the link to notifier: the logs showed outgoing timeouts, not internal errors.",
      "Prompt fix: compare the incoming and the outgoing errors of a service before blaming it.",
    ]);
    expect(paragraphs[1]?.className).not.toBe(paragraphs[0]?.className);
  });

  it("says plainly when the round has no analysis", async () => {
    await openReplay(logOf({ analysis: null }));

    expect(analysis()).toHaveTextContent(
      "AnalyseAucune analyse n'a été enregistrée pour cette manche.",
    );
  });
});

describe("ReplayPage, stepping", () => {
  it("goes to the next and the previous step, and no further", async () => {
    await openReplay();

    fireEvent.click(button("Étape précédente"));
    expect(counter()).toBe("Étape 1 sur 6");

    fireEvent.click(button("Étape suivante"));
    fireEvent.click(button("Étape suivante"));
    expect(counter()).toBe("Étape 3 sur 6");
    expect(player()).toHaveTextContent("02:32 / 10:00");
    expect(currentPills()).toEqual([pills()[2]]);

    fireEvent.click(button("Étape précédente"));
    expect(counter()).toBe("Étape 2 sur 6");
  });

  it("goes to a step by its pill", async () => {
    await openReplay();

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[4] }));

    expect(counter()).toBe("Étape 5 sur 6");
    expect(stepTitle()).toBe("Diagnostic 2 · Latence réseau sur tasks");
    expect(currentPills()[0]).toHaveAccessibleName(LOST_PILLS[4]);
  });

  it("colors the pill on screen by its actor, and the steps played", async () => {
    await openReplay();
    expect(pills()[0]).toHaveClass(playerStyles.current, playerStyles.red);

    fireEvent.click(button("Étape suivante"));

    const [attack, promql, restart] = pills();
    // The attack was played; the call on screen is Blue's; the rest is ahead.
    expect(attack).toHaveClass(playerStyles.reached);
    expect(attack).not.toHaveClass(playerStyles.current);
    expect(promql).toHaveClass(
      playerStyles.reached,
      playerStyles.current,
      playerStyles.blue,
    );
    expect(restart).not.toHaveClass(playerStyles.reached);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[5] }));
    expect(pills()[5]).toHaveClass(playerStyles.current, playerStyles.referee);
  });

  it("follows the arrows, Home and End anywhere in the player", async () => {
    const user = userEvent.setup();
    await openReplay();
    playButton().focus();

    await user.keyboard("{ArrowRight}");
    expect(counter()).toBe("Étape 2 sur 6");
    await user.keyboard("{End}");
    expect(counter()).toBe("Étape 6 sur 6");
    await user.keyboard("{ArrowRight}");
    expect(counter()).toBe("Étape 6 sur 6");
    await user.keyboard("{ArrowLeft}");
    expect(counter()).toBe("Étape 5 sur 6");
    await user.keyboard("{Home}");
    expect(counter()).toBe("Étape 1 sur 6");
    // The focus stays on the button.
    expect(playButton()).toHaveFocus();
    // Keys with a modifier are left to the browser.
    await user.keyboard("{Shift>}{ArrowRight}{/Shift}");
    expect(counter()).toBe("Étape 1 sur 6");
  });

  it("makes the step list one stop of the Tab order, moved by the arrows", async () => {
    const user = userEvent.setup();
    await openReplay();
    button("Étape suivante").focus();

    await user.tab();
    expect(pills()[0]).toHaveFocus();
    expect(pills().map((pill) => pill.tabIndex)).toEqual([
      0, -1, -1, -1, -1, -1,
    ]);

    await user.keyboard("{ArrowRight}");
    expect(pills()[1]).toHaveFocus();
    expect(currentPills()).toEqual([pills()[1]]);
    expect(counter()).toBe("Étape 2 sur 6");

    await user.keyboard("{End}");
    expect(pills()[5]).toHaveFocus();
    expect(pills().map((pill) => pill.tabIndex)).toEqual([
      -1, -1, -1, -1, -1, 0,
    ]);

    // Enter on a pill puts its step on screen.
    pills()[2]?.focus();
    await user.keyboard("{Enter}");
    expect(counter()).toBe("Étape 3 sur 6");
  });

  it("says the step the reader moved to, once", async () => {
    await openReplay();
    expect(announced()).toBe("");

    fireEvent.click(button("Étape suivante"));
    expect(announced()).toBe("Étape 2 sur 6, 01:41, Blue : Requête Prometheus");

    fireEvent.keyDown(button("Étape suivante"), { key: "End" });
    expect(announced()).toBe(
      "Étape 6 sur 6, 06:04, Arbitre : Manche terminée · Pas de diagnostic correct à temps",
    );

    // Nothing moved, nothing new to say.
    fireEvent.click(button("Étape suivante"));
    expect(announced()).toBe(
      "Étape 6 sur 6, 06:04, Arbitre : Manche terminée · Pas de diagnostic correct à temps",
    );
  });

  it("lets the focus say the step when the arrows move it along the pills", async () => {
    await openReplay();

    fireEvent.keyDown(pills()[0] as HTMLElement, { key: "ArrowRight" });

    expect(pills()[1]).toHaveFocus();
    expect(announced()).toBe("");
  });
});

describe("ReplayPage, timeline", () => {
  it("lists the steps and the markers of the referee in one table", async () => {
    await openReplay();

    const card = screen.getByRole("region", { name: "Déroulé" });
    const rows = within(card).getAllByRole("row");
    // The header, six steps and four markers.
    expect(rows).toHaveLength(11);
    expect(card).toHaveTextContent("Les SLO passent au rouge");
    expect(card).toHaveTextContent("Panne appliquée");
    expect(card).toHaveTextContent("Première action de Blue37 s");
  });

  it("opens a step of the timeline in the player", async () => {
    await openReplay();

    const card = screen.getByRole("region", { name: "Déroulé" });
    fireEvent.click(
      within(card).getByRole("button", {
        name: "Voir cette étape : Diagnostic 2 · Latence réseau sur tasks",
      }),
    );

    expect(counter()).toBe("Étape 5 sur 6");
    expect(
      within(card)
        .getAllByRole("row")
        .filter((row) => row.getAttribute("aria-current") === "step"),
    ).toHaveLength(1);
  });
});

describe("ReplayPage, playing", () => {
  it("plays one step every 1.8 s and stops on the last one", async () => {
    await openReplay();
    vi.useFakeTimers();

    fireEvent.click(playButton());
    expect(playButton()).toHaveAttribute("aria-pressed", "true");

    await advance(PLAY_INTERVAL_MS - 1);
    expect(counter()).toBe("Étape 1 sur 6");
    await advance(1);
    expect(counter()).toBe("Étape 2 sur 6");

    for (const step of [3, 4, 5, 6]) {
      await advance(PLAY_INTERVAL_MS);
      expect(counter()).toBe(`Étape ${step} sur 6`);
    }
    expect(playButton()).toHaveAttribute("aria-pressed", "false");

    await advance(10 * PLAY_INTERVAL_MS);
    expect(counter()).toBe("Étape 6 sur 6");
  });

  it("pauses, and starts over when played from the end", async () => {
    await openReplay(LOST, "?step=6");
    vi.useFakeTimers();

    fireEvent.click(playButton());
    expect(counter()).toBe("Étape 1 sur 6");
    await advance(PLAY_INTERVAL_MS);
    expect(counter()).toBe("Étape 2 sur 6");

    fireEvent.click(playButton());
    expect(playButton()).toHaveAttribute("aria-pressed", "false");
    await advance(5 * PLAY_INTERVAL_MS);
    expect(counter()).toBe("Étape 2 sur 6");
  });

  it("goes on from a step chosen while it plays", async () => {
    await openReplay();
    vi.useFakeTimers();
    fireEvent.click(playButton());
    await advance(1_000);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[3] }));
    await advance(1_000);
    expect(counter()).toBe("Étape 4 sur 6");
    await advance(PLAY_INTERVAL_MS - 1_000);
    expect(counter()).toBe("Étape 5 sur 6");
    expect(playButton()).toHaveAttribute("aria-pressed", "true");
  });

  it("says nothing while it plays", async () => {
    await openReplay();
    vi.useFakeTimers();
    fireEvent.click(button("Étape suivante"));
    expect(announced()).not.toBe("");

    fireEvent.click(playButton());
    await advance(PLAY_INTERVAL_MS);

    expect(counter()).toBe("Étape 3 sur 6");
    expect(announced()).toBe("");
  });

  it("holds while the tab is hidden, and goes on when it is back", async () => {
    await openReplay();
    vi.useFakeTimers();
    fireEvent.click(playButton());

    hidePage();
    await advance(10 * PLAY_INTERVAL_MS);
    expect(counter()).toBe("Étape 1 sur 6");
    expect(playButton()).toHaveAttribute("aria-pressed", "true");

    showPage();
    await advance(PLAY_INTERVAL_MS);
    expect(counter()).toBe("Étape 2 sur 6");
  });

  it("still steps and plays under reduced motion", async () => {
    fakeReducedMotion(true);
    await openReplay();
    vi.useFakeTimers();

    fireEvent.click(button("Étape suivante"));
    expect(counter()).toBe("Étape 2 sur 6");

    fireEvent.click(playButton());
    await advance(PLAY_INTERVAL_MS);
    expect(counter()).toBe("Étape 3 sur 6");
    // The bars are where the step puts them, without waiting for motion.
    expect(points()[0]?.[1]).toBe("7.4%");
  });
});

describe("ReplayPage, points at each step", () => {
  it("shows the score after the step, on the scale of the round", async () => {
    await openReplay();

    expect(points()).toEqual([
      [`Red${PLAYED_BY}claude-sonnet-5-50`, "0%"],
      [`Blue${PLAYED_BY}claude-opus-5-50`, "0%"],
    ]);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[3] }));
    expect(points()).toEqual([
      [`Red${PLAYED_BY}claude-sonnet-5-520`, "14.8%"],
      [`Blue${PLAYED_BY}claude-opus-5-520`, "14.8%"],
    ]);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[5] }));
    expect(points()).toEqual([
      [`Red${PLAYED_BY}claude-sonnet-5-5135`, "100%"],
      [`Blue${PLAYED_BY}claude-opus-5-540`, "29.6%"],
    ]);
  });

  it("prints a penalty below zero with an empty bar", async () => {
    await openReplay(
      logOf({
        steps: [
          {
            ...callStep(10, "restart", { service: "tasks" }),
            score: { red: 30, blue: -10 },
          },
        ],
      }),
    );

    expect(points()).toEqual([
      [`Red${PLAYED_BY}claude-sonnet-5-530`, "100%"],
      [`Blue${PLAYED_BY}claude-opus-5-5-10`, "0%"],
    ]);
  });
});

describe("ReplayPage, who played each side", () => {
  it("names the models the other way round in a round where the roles were swapped", async () => {
    await openReplay(
      logOf({
        summary: {
          players: {
            red: {
              kind: "ai",
              model: "claude-opus-5-5",
              connection: "api_credits",
            },
            blue: {
              kind: "ai",
              model: "claude-sonnet-5-5",
              connection: "api_credits",
            },
          },
        },
      }),
    );

    expect(points().map(([text]) => text)).toEqual([
      `Red${PLAYED_BY}claude-opus-5-50`,
      `Blue${PLAYED_BY}claude-sonnet-5-50`,
    ]);
  });

  it("names a baseline, and nobody for a round recorded without its players", async () => {
    await openReplay(
      logOf({
        summary: {
          players: {
            red: { kind: "random", seed: 3 },
            blue: { kind: "runbook" },
          },
        },
      }),
    );
    expect(points().map(([text]) => text)).toEqual([
      `Red${PLAYED_BY}${BASELINE.red}0`,
      `Blue${PLAYED_BY}${BASELINE.blue}0`,
    ]);
  });

  it("shows no player when the round has none recorded", async () => {
    await openReplay(logOf({ summary: { players: null } }));
    expect(points().map(([text]) => text)).toEqual(["Red0", "Blue0"]);
  });
});

describe("ReplayPage, links to a step", () => {
  it("opens the step of the URL", async () => {
    await openReplay(LOST, "?step=4");

    expect(counter()).toBe("Étape 4 sur 6");
    expect(stepTitle()).toBe("Diagnostic 1 · Perte de paquets sur tasks");
  });

  it("opens the last step for a step past the end, and says so in the URL", async () => {
    const { router } = await openReplay(LOST, "?step=99");

    expect(counter()).toBe("Étape 6 sur 6");
    await waitFor(() =>
      expect(router.state.location.search).toBe("?vue=technique&step=6"),
    );
  });

  it("opens the first step for a step it cannot read", async () => {
    const { router } = await openReplay(LOST, "?step=two");

    expect(counter()).toBe("Étape 1 sur 6");
    expect(router.state.location.search).toBe("?vue=technique&step=two");
  });

  it("keeps the URL on the step on screen, without adding to the history", async () => {
    const { router } = await openReplay();
    vi.useFakeTimers();
    const navigations: string[] = [];
    router.subscribe((state) => {
      if (state.navigation.state === "idle") {
        navigations.push(state.location.search);
      }
    });

    fireEvent.click(button("Étape suivante"));
    fireEvent.click(button("Étape suivante"));
    fireEvent.click(button("Étape suivante"));
    await advance(URL_DELAY_MS);

    expect(router.state.location.search).toBe("?vue=technique&step=4");
    expect(router.state.historyAction).toBe("REPLACE");
    expect(router.state.location.pathname).toBe(replayPath(ROUND_ID));
    // Moving fast writes the URL once, for the step the reader stopped on.
    expect(navigations).toEqual(["?vue=technique&step=4"]);
  });

  it("writes nothing in the URL while the first step is on screen", async () => {
    const { router } = await openReplay();
    vi.useFakeTimers();

    await advance(10 * URL_DELAY_MS);

    expect(router.state.location.search).toBe(TECHNICAL);
  });
});

describe("ReplayPage, a round being played", () => {
  it("shows Blue's steps as in progress, without anything of Red", async () => {
    await openReplay(RUNNING);

    expect(title()).toHaveTextContent("Cette manche est encore en cours");
    expect(screen.getByText("Replay · Manche 03")).toBeInTheDocument();
    expect(screen.getByText("En cours")).toBeInTheDocument();
    expect(
      screen.getByText("Panne masquée jusqu'à la fin"),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        /Seules les étapes de Blue s'affichent pendant la manche/,
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Suivre en direct" }),
    ).toHaveAttribute("href", paths.live);

    expect(pillNames()).toEqual([
      "01:17, Blue : Requête Prometheus",
      "01:40, Blue : Pods",
    ]);
    expect(
      within(analysis()).getByText(
        "Pas d'analyse pendant que la manche se joue.",
      ),
    ).toBeInTheDocument();
  });

  it("says a call is waiting for its result, and that nothing was written", async () => {
    await openReplay(RUNNING, "?step=2");

    expect(
      within(stepCard()).getByText("En attente du résultat"),
    ).toBeInTheDocument();
    expect(
      within(stepCard()).getByText("Rien n'a été écrit avant cette étape."),
    ).toBeInTheDocument();
    expect(panel()).toEqual(["k8s get pods -n arena", "Résultat : en cours…"]);
  });

  it("refreshes, and keeps the step on screen when the round ends", async () => {
    const blueSteps = LOST.steps.filter((step) => step.actor === "blue");
    const playing = logOf({
      steps: blueSteps,
      summary: { outcome: null, attack: null, attack_effective: null },
      round: { phase: "in_progress", winner: null, finished_at: null },
      analysis: null,
    });
    const first = answer.held();
    const api = fakeApi({ log: [first, answer.json(LOST)] });
    const router = renderApp(`${replayPath(ROUND_ID)}${TECHNICAL}`, { api });
    await screen.findByText("Chargement de la manche…", {}, OPEN);
    vi.useFakeTimers();
    first.release(answer.json(playing));
    await advance(0);

    expect(counter()).toBe("Étape 1 sur 4");
    fireEvent.click(button("Étape suivante"));
    expect(stepTitle()).toBe("Redémarrage · tasks");

    await advance(LIVE_POLL_MS);

    expect(api.requestsTo("log")).toHaveLength(2);
    expect(title()).toHaveTextContent("Pourquoi Blue a perdu cette manche");
    // Red's attack came first: the same step is now the third.
    expect(counter()).toBe("Étape 3 sur 6");
    expect(stepTitle()).toBe("Redémarrage · tasks");
    await advance(URL_DELAY_MS);
    expect(router.state.location.search).toBe("?vue=technique&step=3");

    // A finished round is not refreshed any more.
    await advance(10 * LIVE_POLL_MS);
    expect(api.requestsTo("log")).toHaveLength(2);
  });

  it("keeps what it has when a refresh fails, and says since when", async () => {
    const first = answer.held();
    const api = fakeApi({ log: [first, answer.unreachable()] });
    renderApp(`${replayPath(ROUND_ID)}${TECHNICAL}`, { api });
    await screen.findByText("Chargement de la manche…", {}, OPEN);
    vi.useFakeTimers();
    first.release(answer.json(RUNNING));
    await advance(0);

    // The refresh, then its two retries.
    await advance(LIVE_POLL_MS + 100);

    expect(
      screen.getByText(
        /^L'arbitre est injoignable\. Affichage des données chargées à/,
      ),
    ).toBeInTheDocument();
    expect(counter()).toBe("Étape 1 sur 2");
  });

  it("waits for Blue's first step", async () => {
    await openReplay(logOf({ ...runningParts(), steps: [] }));

    expect(player()).toHaveTextContent(
      "Blue n'a encore appelé aucun outil. Ses étapes s'affichent ici au fil de la manche.",
    );
    expect(within(player()).queryByRole("button")).not.toBeInTheDocument();
  });
});

/** The summary of a round in progress, for `logOf`. */
function runningParts() {
  return {
    summary: { outcome: null, attack: null, attack_effective: null },
    round: { phase: "in_progress" as const, winner: null, finished_at: null },
    analysis: null,
  };
}

describe("ReplayPage, every outcome", () => {
  it.each<[RoundOutcome, Side | null, string, string]>([
    [
      "recovered",
      "blue",
      "Comment Blue a gagné cette manche",
      "Gagnée par Blue",
    ],
    [
      "open_timed_out",
      null,
      "Pourquoi cette manche n'a pas de vainqueur",
      "Sans vainqueur",
    ],
    [
      "attack_timed_out",
      "blue",
      "Pourquoi Red a déclaré forfait sur cette manche",
      "Gagnée par Blue",
    ],
    [
      "in_progress_timed_out",
      "red",
      "Pourquoi Blue a perdu cette manche",
      "Gagnée par Red",
    ],
    [
      "recovering_timed_out",
      "red",
      "Pourquoi Blue a perdu cette manche",
      "Gagnée par Red",
    ],
  ])("titles a round that ended %s", async (outcome, winner, heading, pill) => {
    const hadAttack =
      outcome !== "open_timed_out" && outcome !== "attack_timed_out";
    await openReplay(
      endedLog(outcome, winner, hadAttack ? LOST.summary.attack : null),
    );

    expect(title()).toHaveTextContent(heading);
    expect(screen.getByText(pill)).toBeInTheDocument();
    expect(
      screen.getByText(
        hadAttack ? "Perte de paquets · notifier" : "Aucune attaque appliquée",
      ),
    ).toBeInTheDocument();
  });

  it("says how a round with no step ended", async () => {
    await openReplay(logOf({ steps: [], analysis: null }));

    expect(title()).toHaveTextContent("Pourquoi Blue a perdu cette manche");
    expect(player()).toHaveTextContent(
      "Cette manche n'a aucune étape à revoir.",
    );
    expect(analysis()).toHaveTextContent(
      "Aucune analyse n'a été enregistrée pour cette manche.",
    );
  });
});

describe("ReplayPage, text from the players", () => {
  it("shows the reasoning as text, markup and all", async () => {
    const reasoning =
      '<img src="x" onerror="alert(1)"><b>Restart</b> **tasks**\nthen <script>check()</script>';
    await openReplay(
      logOf({
        steps: [
          { ...callStep(10, "restart", { service: "tasks" }), reasoning },
        ],
      }),
    );

    const statement = within(stepCard()).getByText(/onerror/);
    expect(statement.textContent).toBe(reasoning);
    expect(stepCard().querySelector("img, b, script")).toBeNull();
  });

  it("shows an output and a call as text, markup and all", async () => {
    const step = callStep(10, "logs", { service: "<i>tasks</i>" });
    step.result = { ...step.result!, output: "<h1>pwned</h1>" };
    await openReplay(logOf({ steps: [step] }));

    expect(panel()).toEqual([
      'logs "<i>tasks</i>"',
      "Résultat : <h1>pwned</h1>",
    ]);
    expect(stepCard().querySelector("h1, i")).toBeNull();
  });

  it("skips a step of a kind it does not know", async () => {
    const paused = { ...finishedStep(200, "recovered"), type: "paused" };
    await openReplay(
      logOf({ steps: [attackStep(64), paused, ...LOST.steps.slice(1)] }),
    );

    expect(pills()).toHaveLength(6);
  });
});

describe("ReplayPage, without a round", () => {
  it("sends the reader to the results, and asks the referee nothing", async () => {
    const api = fakeApi();
    renderApp(paths.replay, { api });

    expect(
      await screen.findByRole("heading", { level: 1, name: "Replay" }, OPEN),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", {
        level: 2,
        name: "Choisissez une manche à revoir",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Aller aux résultats" }),
    ).toHaveAttribute("href", paths.results);
    expect(
      screen.getByRole("link", { name: "Résultats du tournoi" }),
    ).toHaveAttribute("href", paths.results);
    expect(api.requests).toEqual([]);
  });
});

describe("ReplayPage, loading and failures", () => {
  it("says the round is loading", async () => {
    await openWith(answer.pending());

    expect(
      within(screen.getByRole("main")).getByRole("status"),
    ).toHaveTextContent("Chargement de la manche…");
    expect(
      screen.getByRole("link", { name: "Résultats du tournoi" }),
    ).toHaveAttribute("href", paths.results);
  });

  it.each([
    [
      "an unknown round",
      answer.refereeError("round_not_found"),
      "Cette manche n'existe pas",
      false,
    ],
    [
      "a malformed id",
      answer.refereeError("invalid_request"),
      "L'arbitre a refusé la requête",
      false,
    ],
    [
      "a referee that is not running",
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
      "another server",
      answer.text("<html></html>", { contentType: "text/html" }),
      "Réponse inattendue",
      true,
    ],
    [
      "a log of another shape",
      answer.json({ summary: {}, steps: "none" }),
      "Réponse inattendue",
      true,
    ],
  ])("says what went wrong for %s", async (_, given, message, canRetry) => {
    await openWith(given);

    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(screen.queryByRole("button", { name: "Réessayer" }) !== null).toBe(
      canRetry,
    );
    expect(
      screen.queryByRole("region", { name: "Lecture de la manche" }),
    ).toBeNull();
  });

  it("says the referee did not answer in time", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openWith(answer.pending());

    // Three attempts, each given up after the timeout.
    await advance(3 * READ_TIMEOUT_MS + 1_000);

    expect(screen.getByRole("alert")).toHaveTextContent(
      "L'arbitre n'a pas répondu à temps",
    );
  });

  it("loads the round after trying again", async () => {
    const api = fakeApi({
      log: [
        answer.refereeError("internal"),
        answer.refereeError("internal"),
        answer.json(LOST),
      ],
    });
    renderApp(`${replayPath(ROUND_ID)}${TECHNICAL}`, { api });
    await screen.findByRole("alert", {}, OPEN);

    fireEvent.click(screen.getByRole("button", { name: "Réessayer" }));

    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Pourquoi Blue a perdu cette manche",
      }),
    ).toBeInTheDocument();
  });
});
