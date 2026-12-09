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

/** Opens the replay of `log`, `search` after its path, once it is loaded. */
async function openReplay(log: RoundLog = LOST, search = "") {
  const api = fakeApi({ log: answer.json(log) });
  const router = renderApp(`${replayPath(log.summary.round.id)}${search}`, {
    api,
  });
  await screen.findByRole("region", { name: "Round playback" }, OPEN);
  return { api, router };
}

/** Opens the replay of `ROUND_ID`, the referee answering `given`. */
async function openWith(given: Answer) {
  const api = fakeApi({ log: given });
  const router = renderApp(replayPath(ROUND_ID), { api });
  await screen.findByRole("heading", { level: 1, name: "Replay" }, OPEN);
  return { api, router };
}

const title = () => screen.getByRole("heading", { level: 1 });
const player = () => screen.getByRole("region", { name: "Round playback" });
const button = (name: string) => within(player()).getByRole("button", { name });
const playButton = () => button("Play");
const stepList = () =>
  within(player()).getByRole("list", { name: "Steps of the round" });
const pills = () => within(stepList()).getAllByRole("button");
const pillNames = () =>
  pills().map((pill) => pill.getAttribute("aria-label") ?? "");
const currentPills = () =>
  pills().filter((pill) => pill.getAttribute("aria-current") === "step");
/** "Step 3 of 6", as the player prints it. */
const counter = () =>
  within(player()).getByText(
    (_, element) =>
      element?.tagName === "SPAN" &&
      /^Step \d+ of \d+$/.test(element.textContent ?? ""),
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
  within(screen.getByRole("region", { name: "Points at this step" }))
    .getAllByRole("listitem")
    .map((item) => [
      item.textContent,
      item.querySelector<HTMLElement>('[aria-hidden="true"] > div')?.style
        .width,
    ]);
const analysis = () => screen.getByRole("region", { name: "Analysis" });

/** Runs the clock of fake timers by `ms`, and what it sets off. */
async function advance(ms: number) {
  await act(() => vi.advanceTimersByTimeAsync(ms));
}

const LOST_PILLS = [
  "01:04, Red: Attack · Packet loss on notifier",
  "01:41, Blue: Prometheus query",
  "02:32, Blue: Restart · tasks",
  "03:10, Blue: Diagnosis 1 · Packet loss on tasks",
  "05:20, Blue: Diagnosis 2 · Network latency on tasks",
  "06:04, Referee: Round finished · No correct diagnosis in time",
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

    expect(title()).toHaveTextContent("Why Blue lost this round");
    expect(screen.getByText("Replay · Round 02")).toBeInTheDocument();
    expect(screen.getByText("Won by Red")).toBeInTheDocument();
    expect(screen.getByText("Packet loss · notifier")).toBeInTheDocument();
    expect(document.title).toBe("Replay · Chaos Arena");
  });

  it("links back to the results of the tournament of the round", async () => {
    await openReplay();

    expect(
      screen.getByRole("link", { name: "Tournament results" }),
    ).toHaveAttribute("href", resultsPath(TOURNAMENT_ID));
  });

  it("opens paused on the first step of six", async () => {
    await openReplay();

    expect(counter()).toBe("Step 1 of 6");
    expect(player()).toHaveTextContent("01:04 / 10:00");
    expect(player()).toHaveTextContent("Round clock 01:04 of 10:00");
    expect(playButton()).toHaveAttribute("aria-pressed", "false");
    expect(button("Previous step")).toHaveAttribute("aria-disabled", "true");
    expect(button("Next step")).not.toHaveAttribute("aria-disabled");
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
    expect(card.getByText("Applied")).toBeInTheDocument();
    expect(stepTitle()).toBe("Attack · Packet loss on notifier");
    expect(
      card.getByText(
        "Blue often blames the wrong service. I aim between two services.",
      ),
    ).toBeInTheDocument();
    expect(card.getByText("Attack sent to the referee")).toBeInTheDocument();
    expect(panel()).toEqual([
      "attack type=packet_loss target=notifier intensity=30why: Blue often blames the wrong service.",
      "Result: accepted and applied",
    ]);
  });

  it("shows every kind of step, one after the other", async () => {
    await openReplay();
    const next = () => fireEvent.click(button("Next step"));

    next();
    expect(counter()).toBe("Step 2 of 6");
    expect(stepTitle()).toBe("Prometheus query");
    expect(within(stepCard()).getByText("Allowed")).toBeInTheDocument();
    expect(
      within(stepCard()).getByText("Call sent to the referee"),
    ).toBeInTheDocument();
    expect(panel()).toEqual([
      "promql sum by (service) (rate(http_errors[30s]))",
      "Result: gateway 4.1 %   tasks 6.8 %",
    ]);

    next();
    expect(stepTitle()).toBe("Restart · tasks");
    expect(within(stepCard()).getByText("Useless action")).toBeInTheDocument();
    expect(panel()).toEqual([
      "action restart tasks",
      "Result: restarted; error rate unchanged",
    ]);

    next();
    expect(stepTitle()).toBe("Diagnosis 1 · Packet loss on tasks");
    expect(
      within(stepCard()).getByText("Partial diagnosis"),
    ).toBeInTheDocument();
    expect(panel()).toEqual([
      "declare declare(service=tasks, kind=packet_loss)",
      "Result: partial: Packet loss on tasks · attempt 1 · 2 attempts leftpartial: right kind, wrong service",
    ]);

    next();
    expect(stepTitle()).toBe("Diagnosis 2 · Network latency on tasks");
    expect(within(stepCard()).getByText("Wrong diagnosis")).toBeInTheDocument();

    next();
    expect(counter()).toBe("Step 6 of 6");
    expect(stepTitle()).toBe("Round finished · No correct diagnosis in time");
    expect(within(stepCard()).getByText("Referee")).toBeInTheDocument();
    expect(within(stepCard()).getByText("Lost by Blue")).toBeInTheDocument();
    expect(
      within(stepCard()).getByText(
        "Time ran out before Blue gave a correct diagnosis. Red's answer sheet: Packet loss on notifier.",
      ),
    ).toBeInTheDocument();
    // The end of the round is no call: no code panel.
    expect(panel()).toEqual([]);
    expect(button("Next step")).toHaveAttribute("aria-disabled", "true");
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
      "AnalysisNo analysis has been recorded for this round.",
    );
  });
});

describe("ReplayPage, stepping", () => {
  it("goes to the next and the previous step, and no further", async () => {
    await openReplay();

    fireEvent.click(button("Previous step"));
    expect(counter()).toBe("Step 1 of 6");

    fireEvent.click(button("Next step"));
    fireEvent.click(button("Next step"));
    expect(counter()).toBe("Step 3 of 6");
    expect(player()).toHaveTextContent("02:32 / 10:00");
    expect(currentPills()).toEqual([pills()[2]]);

    fireEvent.click(button("Previous step"));
    expect(counter()).toBe("Step 2 of 6");
  });

  it("goes to a step by its pill", async () => {
    await openReplay();

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[4] }));

    expect(counter()).toBe("Step 5 of 6");
    expect(stepTitle()).toBe("Diagnosis 2 · Network latency on tasks");
    expect(currentPills()[0]).toHaveAccessibleName(LOST_PILLS[4]);
  });

  it("colors the pill on screen by its actor, and the steps played", async () => {
    await openReplay();
    expect(pills()[0]).toHaveClass(playerStyles.current, playerStyles.red);

    fireEvent.click(button("Next step"));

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
    expect(counter()).toBe("Step 2 of 6");
    await user.keyboard("{End}");
    expect(counter()).toBe("Step 6 of 6");
    await user.keyboard("{ArrowRight}");
    expect(counter()).toBe("Step 6 of 6");
    await user.keyboard("{ArrowLeft}");
    expect(counter()).toBe("Step 5 of 6");
    await user.keyboard("{Home}");
    expect(counter()).toBe("Step 1 of 6");
    // The focus stays on the button.
    expect(playButton()).toHaveFocus();
    // Keys with a modifier are left to the browser.
    await user.keyboard("{Shift>}{ArrowRight}{/Shift}");
    expect(counter()).toBe("Step 1 of 6");
  });

  it("makes the step list one stop of the Tab order, moved by the arrows", async () => {
    const user = userEvent.setup();
    await openReplay();
    button("Next step").focus();

    await user.tab();
    expect(pills()[0]).toHaveFocus();
    expect(pills().map((pill) => pill.tabIndex)).toEqual([
      0, -1, -1, -1, -1, -1,
    ]);

    await user.keyboard("{ArrowRight}");
    expect(pills()[1]).toHaveFocus();
    expect(currentPills()).toEqual([pills()[1]]);
    expect(counter()).toBe("Step 2 of 6");

    await user.keyboard("{End}");
    expect(pills()[5]).toHaveFocus();
    expect(pills().map((pill) => pill.tabIndex)).toEqual([
      -1, -1, -1, -1, -1, 0,
    ]);

    // Enter on a pill puts its step on screen.
    pills()[2]?.focus();
    await user.keyboard("{Enter}");
    expect(counter()).toBe("Step 3 of 6");
  });

  it("says the step the reader moved to, once", async () => {
    await openReplay();
    expect(announced()).toBe("");

    fireEvent.click(button("Next step"));
    expect(announced()).toBe("Step 2 of 6, 01:41, Blue: Prometheus query");

    fireEvent.keyDown(button("Next step"), { key: "End" });
    expect(announced()).toBe(
      "Step 6 of 6, 06:04, Referee: Round finished · No correct diagnosis in time",
    );

    // Nothing moved, nothing new to say.
    fireEvent.click(button("Next step"));
    expect(announced()).toBe(
      "Step 6 of 6, 06:04, Referee: Round finished · No correct diagnosis in time",
    );
  });

  it("lets the focus say the step when the arrows move it along the pills", async () => {
    await openReplay();

    fireEvent.keyDown(pills()[0] as HTMLElement, { key: "ArrowRight" });

    expect(pills()[1]).toHaveFocus();
    expect(announced()).toBe("");
  });
});

describe("ReplayPage, playing", () => {
  it("plays one step every 1.8 s and stops on the last one", async () => {
    await openReplay();
    vi.useFakeTimers();

    fireEvent.click(playButton());
    expect(playButton()).toHaveAttribute("aria-pressed", "true");

    await advance(PLAY_INTERVAL_MS - 1);
    expect(counter()).toBe("Step 1 of 6");
    await advance(1);
    expect(counter()).toBe("Step 2 of 6");

    for (const step of [3, 4, 5, 6]) {
      await advance(PLAY_INTERVAL_MS);
      expect(counter()).toBe(`Step ${step} of 6`);
    }
    expect(playButton()).toHaveAttribute("aria-pressed", "false");

    await advance(10 * PLAY_INTERVAL_MS);
    expect(counter()).toBe("Step 6 of 6");
  });

  it("pauses, and starts over when played from the end", async () => {
    await openReplay(LOST, "?step=6");
    vi.useFakeTimers();

    fireEvent.click(playButton());
    expect(counter()).toBe("Step 1 of 6");
    await advance(PLAY_INTERVAL_MS);
    expect(counter()).toBe("Step 2 of 6");

    fireEvent.click(playButton());
    expect(playButton()).toHaveAttribute("aria-pressed", "false");
    await advance(5 * PLAY_INTERVAL_MS);
    expect(counter()).toBe("Step 2 of 6");
  });

  it("goes on from a step chosen while it plays", async () => {
    await openReplay();
    vi.useFakeTimers();
    fireEvent.click(playButton());
    await advance(1_000);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[3] }));
    await advance(1_000);
    expect(counter()).toBe("Step 4 of 6");
    await advance(PLAY_INTERVAL_MS - 1_000);
    expect(counter()).toBe("Step 5 of 6");
    expect(playButton()).toHaveAttribute("aria-pressed", "true");
  });

  it("says nothing while it plays", async () => {
    await openReplay();
    vi.useFakeTimers();
    fireEvent.click(button("Next step"));
    expect(announced()).not.toBe("");

    fireEvent.click(playButton());
    await advance(PLAY_INTERVAL_MS);

    expect(counter()).toBe("Step 3 of 6");
    expect(announced()).toBe("");
  });

  it("holds while the tab is hidden, and goes on when it is back", async () => {
    await openReplay();
    vi.useFakeTimers();
    fireEvent.click(playButton());

    hidePage();
    await advance(10 * PLAY_INTERVAL_MS);
    expect(counter()).toBe("Step 1 of 6");
    expect(playButton()).toHaveAttribute("aria-pressed", "true");

    showPage();
    await advance(PLAY_INTERVAL_MS);
    expect(counter()).toBe("Step 2 of 6");
  });

  it("still steps and plays under reduced motion", async () => {
    fakeReducedMotion(true);
    await openReplay();
    vi.useFakeTimers();

    fireEvent.click(button("Next step"));
    expect(counter()).toBe("Step 2 of 6");

    fireEvent.click(playButton());
    await advance(PLAY_INTERVAL_MS);
    expect(counter()).toBe("Step 3 of 6");
    // The bars are where the step puts them, without waiting for motion.
    expect(points()[0]?.[1]).toBe("7.4%");
  });
});

describe("ReplayPage, points at each step", () => {
  it("shows the score after the step, on the scale of the round", async () => {
    await openReplay();

    expect(points()).toEqual([
      ["Red, played by claude-sonnet-5-50", "0%"],
      ["Blue, played by claude-opus-5-50", "0%"],
    ]);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[3] }));
    expect(points()).toEqual([
      ["Red, played by claude-sonnet-5-520", "14.8%"],
      ["Blue, played by claude-opus-5-520", "14.8%"],
    ]);

    fireEvent.click(screen.getByRole("button", { name: LOST_PILLS[5] }));
    expect(points()).toEqual([
      ["Red, played by claude-sonnet-5-5135", "100%"],
      ["Blue, played by claude-opus-5-540", "29.6%"],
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
      ["Red, played by claude-sonnet-5-530", "100%"],
      ["Blue, played by claude-opus-5-5-10", "0%"],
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
      "Red, played by claude-opus-5-50",
      "Blue, played by claude-sonnet-5-50",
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
      "Red, played by random baseline0",
      "Blue, played by runbook0",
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

    expect(counter()).toBe("Step 4 of 6");
    expect(stepTitle()).toBe("Diagnosis 1 · Packet loss on tasks");
  });

  it("opens the last step for a step past the end, and says so in the URL", async () => {
    const { router } = await openReplay(LOST, "?step=99");

    expect(counter()).toBe("Step 6 of 6");
    await waitFor(() => expect(router.state.location.search).toBe("?step=6"));
  });

  it("opens the first step for a step it cannot read", async () => {
    const { router } = await openReplay(LOST, "?step=two");

    expect(counter()).toBe("Step 1 of 6");
    expect(router.state.location.search).toBe("?step=two");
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

    fireEvent.click(button("Next step"));
    fireEvent.click(button("Next step"));
    fireEvent.click(button("Next step"));
    await advance(URL_DELAY_MS);

    expect(router.state.location.search).toBe("?step=4");
    expect(router.state.historyAction).toBe("REPLACE");
    expect(router.state.location.pathname).toBe(replayPath(ROUND_ID));
    // Moving fast writes the URL once, for the step the reader stopped on.
    expect(navigations).toEqual(["?step=4"]);
  });

  it("writes nothing in the URL while the first step is on screen", async () => {
    const { router } = await openReplay();
    vi.useFakeTimers();

    await advance(10 * URL_DELAY_MS);

    expect(router.state.location.search).toBe("");
  });
});

describe("ReplayPage, a round being played", () => {
  it("shows Blue's steps as in progress, without anything of Red", async () => {
    await openReplay(RUNNING);

    expect(title()).toHaveTextContent("This round is still being played");
    expect(screen.getByText("Replay · Round 03")).toBeInTheDocument();
    expect(screen.getByText("In progress")).toBeInTheDocument();
    expect(screen.getByText("Fault hidden until the end")).toBeInTheDocument();
    expect(
      screen.getByText(/Only Blue's steps are shown while the round is played/),
    ).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Watch it live" })).toHaveAttribute(
      "href",
      paths.live,
    );

    expect(pillNames()).toEqual([
      "01:17, Blue: Prometheus query",
      "01:40, Blue: Pods",
    ]);
    expect(
      within(analysis()).getByText(
        "No analysis while the round is being played.",
      ),
    ).toBeInTheDocument();
  });

  it("says a call is waiting for its result, and that nothing was written", async () => {
    await openReplay(RUNNING, "?step=2");

    expect(
      within(stepCard()).getByText("Waiting for the result"),
    ).toBeInTheDocument();
    expect(
      within(stepCard()).getByText("Nothing was written before this step."),
    ).toBeInTheDocument();
    expect(panel()).toEqual(["k8s get pods -n arena", "Result: running…"]);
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
    const router = renderApp(replayPath(ROUND_ID), { api });
    await screen.findByText("Loading the round…", {}, OPEN);
    vi.useFakeTimers();
    first.release(answer.json(playing));
    await advance(0);

    expect(counter()).toBe("Step 1 of 4");
    fireEvent.click(button("Next step"));
    expect(stepTitle()).toBe("Restart · tasks");

    await advance(LIVE_POLL_MS);

    expect(api.requestsTo("log")).toHaveLength(2);
    expect(title()).toHaveTextContent("Why Blue lost this round");
    // Red's attack came first: the same step is now the third.
    expect(counter()).toBe("Step 3 of 6");
    expect(stepTitle()).toBe("Restart · tasks");
    await advance(URL_DELAY_MS);
    expect(router.state.location.search).toBe("?step=3");

    // A finished round is not refreshed any more.
    await advance(10 * LIVE_POLL_MS);
    expect(api.requestsTo("log")).toHaveLength(2);
  });

  it("keeps what it has when a refresh fails, and says since when", async () => {
    const first = answer.held();
    const api = fakeApi({ log: [first, answer.unreachable()] });
    renderApp(replayPath(ROUND_ID), { api });
    await screen.findByText("Loading the round…", {}, OPEN);
    vi.useFakeTimers();
    first.release(answer.json(RUNNING));
    await advance(0);

    // The refresh, then its two retries.
    await advance(LIVE_POLL_MS + 100);

    expect(
      screen.getByText(
        /^The referee is not reachable\. Showing what was loaded at/,
      ),
    ).toBeInTheDocument();
    expect(counter()).toBe("Step 1 of 2");
  });

  it("waits for Blue's first step", async () => {
    await openReplay(logOf({ ...runningParts(), steps: [] }));

    expect(player()).toHaveTextContent(
      "Blue has not called a tool yet. Its steps appear here as the round goes on.",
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
    ["recovered", "blue", "How Blue won this round", "Won by Blue"],
    ["open_timed_out", null, "Why this round had no winner", "No winner"],
    ["attack_timed_out", "blue", "Why Red forfeited this round", "Won by Blue"],
    ["in_progress_timed_out", "red", "Why Blue lost this round", "Won by Red"],
    ["recovering_timed_out", "red", "Why Blue lost this round", "Won by Red"],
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
        hadAttack ? "Packet loss · notifier" : "No attack applied",
      ),
    ).toBeInTheDocument();
  });

  it("says how a round with no step ended", async () => {
    await openReplay(logOf({ steps: [], analysis: null }));

    expect(title()).toHaveTextContent("Why Blue lost this round");
    expect(player()).toHaveTextContent("This round has no step to replay.");
    expect(analysis()).toHaveTextContent(
      "No analysis has been recorded for this round.",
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

    expect(panel()).toEqual(['logs "<i>tasks</i>"', "Result: <h1>pwned</h1>"]);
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
        name: "Choose a round to replay",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Go to the results" }),
    ).toHaveAttribute("href", paths.results);
    expect(
      screen.getByRole("link", { name: "Tournament results" }),
    ).toHaveAttribute("href", paths.results);
    expect(api.requests).toEqual([]);
  });
});

describe("ReplayPage, loading and failures", () => {
  it("says the round is loading", async () => {
    await openWith(answer.pending());

    expect(
      within(screen.getByRole("main")).getByRole("status"),
    ).toHaveTextContent("Loading the round…");
    expect(
      screen.getByRole("link", { name: "Tournament results" }),
    ).toHaveAttribute("href", paths.results);
  });

  it.each([
    [
      "an unknown round",
      answer.refereeError("round_not_found"),
      "This round does not exist",
      false,
    ],
    [
      "a malformed id",
      answer.refereeError("invalid_request"),
      "The referee refused the request",
      false,
    ],
    [
      "a referee that is not running",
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
      "another server",
      answer.text("<html></html>", { contentType: "text/html" }),
      "Unexpected answer",
      true,
    ],
    [
      "a log of another shape",
      answer.json({ summary: {}, steps: "none" }),
      "Unexpected answer",
      true,
    ],
  ])("says what went wrong for %s", async (_, given, message, canRetry) => {
    await openWith(given);

    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(screen.queryByRole("button", { name: "Try again" }) !== null).toBe(
      canRetry,
    );
    expect(screen.queryByRole("region", { name: "Round playback" })).toBeNull();
  });

  it("says the referee did not answer in time", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openWith(answer.pending());

    // Three attempts, each given up after the timeout.
    await advance(3 * READ_TIMEOUT_MS + 1_000);

    expect(screen.getByRole("alert")).toHaveTextContent(
      "The referee did not answer in time",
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
    renderApp(replayPath(ROUND_ID), { api });
    await screen.findByRole("alert", {}, OPEN);

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Why Blue lost this round",
      }),
    ).toBeInTheDocument();
  });
});
