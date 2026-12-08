import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, describe, expect, it } from "vitest";
import {
  answer,
  fakeApi,
  sampleAnswers,
  type AnswerSpec,
  type FakeApi,
} from "../../api/fakeApi.ts";
import { renderApp } from "../../test/renderApp.tsx";
import { samples } from "../../types/generated/samples.ts";
import type { ModelCatalogue, TournamentConfig } from "../../types/index.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

const CREATED = answer.json(samples.Tournament[0], 201);

// A launch ends on the Live screen, whose code the app loads on demand. Load
// it once here, so that waiting for it measures the screen, not the first
// download of its code, which can take longer than a wait under a busy test
// run.
beforeAll(async () => {
  await import("../live/LivePage.tsx");
});

/** Opens the screen with a referee that serves `catalogue` and answers a creation with `create`. */
async function openNewMatch({
  catalogue = sampleCatalogue(),
  create = CREATED,
}: { catalogue?: ModelCatalogue; create?: AnswerSpec } = {}) {
  const api = fakeApi({
    ...sampleAnswers(),
    models: answer.json(catalogue),
    createTournament: create,
  });
  const router = renderApp("/new-match", { api });
  await screen.findByRole("region", { name: "Match summary" });
  return { api, router };
}

const region = (name: string) => within(screen.getByRole("region", { name }));
const summary = () => region("Match summary");
const red = () => region("Red · attack");
const blue = () => region("Blue · defence");
const launchButton = () => summary().getByRole("button");
const estimateText = () =>
  summary().getByText(/ rounds? · /, { selector: "span" });
/** The configurations the fake referee received, oldest first. */
const sent = (api: FakeApi) =>
  api.requestsTo("createTournament").map(({ body }) => body);

const DEFAULT_CONFIG = sampleCatalogue().default_config;

describe("summary bar", () => {
  it("names the matchup, each name after its side", async () => {
    await openNewMatch();

    expect(summary().getByText("Sonnet 5.5")).toHaveTextContent(
      "Red: Sonnet 5.5",
    );
    expect(summary().getByText("Opus 5.5")).toHaveTextContent("Blue: Opus 5.5");
    expect(summary().getByText("vs")).toBeInTheDocument();
  });

  it("gives the rounds and what they are expected to take, under the amber Estimate badge", async () => {
    await openNewMatch();

    expect(estimateText()).toHaveTextContent(
      "20 rounds · about 6 h · about $10.20 in credits",
    );
    const details = estimateText().parentElement;
    expect(details).toHaveTextContent("Estimate");
    expect(details).toHaveAttribute("aria-live", "polite");
  });

  it("follows the rounds, the players and the connection", async () => {
    const user = userEvent.setup();
    await openNewMatch();

    await user.click(screen.getByRole("button", { name: "10" }));
    expect(estimateText()).toHaveTextContent(
      "10 rounds · about 3 h · about $5.10 in credits",
    );

    await user.click(blue().getByRole("button", { name: "Baseline" }));
    expect(summary().getByText("Blue runbook")).toBeInTheDocument();
    expect(estimateText()).toHaveTextContent(
      "10 rounds · about 3 h · about $0.80 in credits",
    );

    await user.click(red().getByRole("radio", { name: "Claude Haiku 5.5" }));
    expect(summary().getByText("Haiku 5.5")).toBeInTheDocument();
    expect(estimateText()).toHaveTextContent(
      "10 rounds · about 3 h · about $0.30 in credits",
    );

    await user.click(
      screen.getByRole("radio", { name: "Claude Code session (claude -p)" }),
    );
    expect(estimateText()).toHaveTextContent(
      "10 rounds · about 3 h · no credits consumed",
    );

    await user.click(red().getByRole("button", { name: "Baseline" }));
    expect(summary().getByText("Random Red")).toBeInTheDocument();
  });

  it("says what the catalogue does not estimate, without the Estimate badge", async () => {
    const catalogue = sampleCatalogue();
    await openNewMatch({
      catalogue: {
        ...catalogue,
        round_duration_estimate_ms: null,
        models: catalogue.models.map((model) => ({
          ...model,
          round_cost_as_red_micro_usd: null,
          round_cost_as_blue_micro_usd: null,
        })),
      },
    });

    expect(estimateText()).toHaveTextContent(
      "20 rounds · duration not estimated · credits not estimated",
    );
    expect(summary().queryByText("Estimate")).not.toBeInTheDocument();
  });
});

describe("launch", () => {
  it("starts the match with the configuration on the screen, then shows the Live screen", async () => {
    const { api, router } = await openNewMatch();

    await userEvent.click(launchButton());

    expect(
      await screen.findByRole("heading", { level: 1, name: "Live" }),
    ).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/live");
    expect(sent(api)).toEqual([DEFAULT_CONFIG]);
  });

  // The three matchups of the evaluation (ROADMAP.md M6-02), as sent.
  it.each<{
    matchup: string;
    choose: () => Promise<void>;
    red: TournamentConfig["red"];
    blue: TournamentConfig["blue"];
  }>([
    {
      matchup: "Red AI vs Blue AI",
      choose: async () => {},
      red: DEFAULT_CONFIG.red,
      blue: DEFAULT_CONFIG.blue,
    },
    {
      matchup: "Red AI vs Blue runbook",
      choose: () =>
        userEvent.click(blue().getByRole("button", { name: "Baseline" })),
      red: DEFAULT_CONFIG.red,
      blue: { kind: "runbook" },
    },
    {
      matchup: "random Red vs Blue AI",
      choose: () =>
        userEvent.click(red().getByRole("button", { name: "Baseline" })),
      red: { kind: "random", seed: null },
      blue: DEFAULT_CONFIG.blue,
    },
  ])("sends $matchup", async ({ choose, red, blue }) => {
    const { api, router } = await openNewMatch();

    await choose();
    await userEvent.click(launchButton());

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toEqual([{ ...DEFAULT_CONFIG, red, blue }]);
  });

  it("sends the rules chosen on the screen", async () => {
    const user = userEvent.setup();
    const { api, router } = await openNewMatch();

    await user.click(screen.getByRole("button", { name: "5" }));
    await user.click(screen.getByRole("button", { name: "Pod killed" }));
    await user.click(screen.getByRole("button", { name: "Bad configuration" }));
    await user.click(launchButton());

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toEqual([
      {
        ...DEFAULT_CONFIG,
        rounds: 5,
        faults: [
          "network_latency",
          "packet_loss",
          "http_error",
          "cpu_stress",
          "memory_stress",
          "scale_to_zero",
        ],
      },
    ]);
  });

  it("says the match is starting while the referee answers, and keeps the focus", async () => {
    const user = userEvent.setup();
    const held = answer.held();
    const { api, router } = await openNewMatch({ create: held });

    await user.click(launchButton());

    expect(launchButton()).toHaveAccessibleName("Starting the match…");
    expect(launchButton()).toHaveAttribute("aria-disabled", "true");
    expect(launchButton()).toHaveFocus();

    await user.click(launchButton());
    await user.keyboard("{Enter}");
    expect(sent(api)).toHaveLength(1);

    held.release(CREATED);

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toHaveLength(1);
  });

  it("never creates two tournaments on a double click", async () => {
    const { api, router } = await openNewMatch();

    await userEvent.dblClick(launchButton());

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toHaveLength(1);
  });

  it("never creates two tournaments on two clicks before the screen renders again", async () => {
    const { api, router } = await openNewMatch();

    const button = launchButton();
    fireEvent.click(button);
    fireEvent.click(button);

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toHaveLength(1);
  });

  it("says a match is already running (409), with the way to the Live screen", async () => {
    const user = userEvent.setup();
    const { api, router } = await openNewMatch({
      create: answer.refereeError("tournament_running", {
        message: "a tournament is running",
      }),
    });

    await user.click(launchButton());

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("A match is already running");
    expect(alert).toHaveTextContent(
      "The referee plays one match at a time. Follow the current one on the Live screen, or start this one once it is over.",
    );
    expect(alert).toHaveTextContent(
      "The referee says: a tournament is running",
    );
    expect(
      screen.getByText("POST /api/tournaments · HTTP 409 · tournament_running"),
    ).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/new-match");
    expect(launchButton()).toHaveAccessibleName("Start the match");
    expect(launchButton()).not.toHaveAttribute("aria-disabled");

    await user.click(
      screen.getByRole("link", { name: "Go to the Live screen" }),
    );

    expect(
      await screen.findByRole("heading", { level: 1, name: "Live" }),
    ).toBeInTheDocument();
    expect(sent(api)).toHaveLength(1);
  });

  it("shows the rule the referee names when it refuses the configuration (422)", async () => {
    const user = userEvent.setup();
    const { api, router } = await openNewMatch({
      create: [
        answer.refereeError("invalid_config", {
          message: "faults must allow at least one kind of fault",
        }),
        CREATED,
      ],
    });

    await user.click(launchButton());

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The configuration was refused");
    expect(alert).toHaveTextContent(
      "It breaks a rule of the referee, named below.",
    );
    expect(alert).toHaveTextContent(
      "The referee says: faults must allow at least one kind of fault",
    );
    expect(
      screen.queryByRole("link", { name: /Live screen/ }),
    ).not.toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/new-match");

    // The user may try again: the referee has the last word.
    await user.click(launchButton());

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toHaveLength(2);
  });

  it("says a launch that got no answer may have started, with the way to the Live screen", async () => {
    const user = userEvent.setup();
    const { api } = await openNewMatch({ create: answer.networkError() });

    await user.click(launchButton());

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("No answer from the referee");
    expect(alert).toHaveTextContent(
      "The request may have gone through all the same: check the Live screen before sending it again.",
    );
    expect(
      screen.getByRole("link", { name: "Check the Live screen" }),
    ).toHaveAttribute("href", "/live");
    expect(
      screen.queryByRole("button", { name: "Try again" }),
    ).not.toBeInTheDocument();
    // A creation is never retried behind the user's back.
    expect(sent(api)).toHaveLength(1);
  });

  it("shows any other failure with the shared error state", async () => {
    const user = userEvent.setup();
    await openNewMatch({ create: answer.refereeError("internal") });

    await user.click(launchButton());

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The referee failed",
    );
    expect(
      screen.queryByRole("link", { name: /Live screen/ }),
    ).not.toBeInTheDocument();
  });
});

describe("launch of a configuration the referee would refuse", () => {
  it("waits for a connection the referee can use, and says so", async () => {
    const user = userEvent.setup();
    const { api, router } = await openNewMatch({
      catalogue: catalogueWith({ available: { api_credits: false } }),
    });
    const reason =
      "Plan API credits is not available on the referee: pick another connection.";

    expect(
      summary()
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual([reason]);
    expect(launchButton()).toHaveAttribute("aria-disabled", "true");
    expect(launchButton()).toHaveAccessibleDescription(reason);

    await user.click(launchButton());
    expect(sent(api)).toEqual([]);

    await user.click(
      screen.getByRole("radio", { name: "Claude Code session (claude -p)" }),
    );

    expect(summary().queryByRole("listitem")).not.toBeInTheDocument();
    expect(launchButton()).not.toHaveAttribute("aria-disabled");

    await user.click(launchButton());

    await waitFor(() => expect(router.state.location.pathname).toBe("/live"));
    expect(sent(api)).toEqual([
      {
        ...DEFAULT_CONFIG,
        red: { ...DEFAULT_CONFIG.red, connection: "claude_code_session" },
        blue: { ...DEFAULT_CONFIG.blue, connection: "claude_code_session" },
      },
    ]);
  });

  it("waits for a fault when the default allows none", async () => {
    const user = userEvent.setup();
    const { api } = await openNewMatch({
      catalogue: catalogueWith({ defaults: { faults: [] } }),
    });

    expect(launchButton()).toHaveAccessibleDescription(
      "Allow at least one fault.",
    );
    await user.click(launchButton());
    expect(sent(api)).toEqual([]);

    await user.click(screen.getByRole("button", { name: "Packet loss" }));

    expect(launchButton()).not.toHaveAttribute("aria-disabled");
  });

  it("waits for a number of rounds within the bounds", async () => {
    const user = userEvent.setup();
    await openNewMatch({
      catalogue: catalogueWith({ defaults: { rounds: 40 } }),
    });

    expect(launchButton()).toHaveAccessibleDescription(
      "A match has 1 to 20 rounds, not 40.",
    );

    await user.click(screen.getByRole("button", { name: "20" }));

    expect(launchButton()).not.toHaveAttribute("aria-disabled");
    expect(launchButton()).not.toHaveAttribute("aria-describedby");
  });
});
