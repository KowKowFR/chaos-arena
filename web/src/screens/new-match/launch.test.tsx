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
  await screen.findByRole("region", { name: "Récapitulatif du match" });
  return { api, router };
}

const region = (name: string) => within(screen.getByRole("region", { name }));
const summary = () => region("Récapitulatif du match");
const red = () => region("Red · attaque");
const blue = () => region("Blue · défense");
const launchButton = () => summary().getByRole("button");
const estimateText = () =>
  summary().getByText(/ manches? · /, { selector: "span" });
/** The configurations the fake referee received, oldest first. */
const sent = (api: FakeApi) =>
  api.requestsTo("createTournament").map(({ body }) => body);

const DEFAULT_CONFIG = sampleCatalogue().default_config;

describe("summary bar", () => {
  it("names the matchup, each name after its side", async () => {
    await openNewMatch();

    expect(summary().getByText("Sonnet 5.5")).toHaveTextContent(
      "Red : Sonnet 5.5",
    );
    expect(summary().getByText("Opus 5.5")).toHaveTextContent(
      "Blue : Opus 5.5",
    );
    expect(summary().getByText("contre")).toBeInTheDocument();
  });

  it("gives the rounds and what they are expected to take, under the amber Estimate badge", async () => {
    await openNewMatch();

    expect(estimateText()).toHaveTextContent(
      "20 manches · environ 6 h · environ 10,20 $ de crédits",
    );
    const details = estimateText().parentElement;
    expect(details).toHaveTextContent("Estimation");
    expect(details).toHaveAttribute("aria-live", "polite");
  });

  it("follows the rounds, the players and the connection", async () => {
    const user = userEvent.setup();
    await openNewMatch();

    await user.click(screen.getByRole("button", { name: "10" }));
    expect(estimateText()).toHaveTextContent(
      "10 manches · environ 3 h · environ 5,10 $ de crédits",
    );

    await user.click(blue().getByRole("button", { name: "Référence" }));
    expect(summary().getByText("Blue runbook")).toBeInTheDocument();
    expect(estimateText()).toHaveTextContent(
      "10 manches · environ 3 h · environ 0,80 $ de crédits",
    );

    await user.click(red().getByRole("radio", { name: "Claude Haiku 5.5" }));
    expect(summary().getByText("Haiku 5.5")).toBeInTheDocument();
    expect(estimateText()).toHaveTextContent(
      "10 manches · environ 3 h · environ 0,30 $ de crédits",
    );

    await user.click(
      screen.getByRole("radio", { name: "Session Claude Code (claude -p)" }),
    );
    expect(estimateText()).toHaveTextContent(
      "10 manches · environ 3 h · aucun crédit consommé",
    );

    await user.click(red().getByRole("button", { name: "Référence" }));
    expect(summary().getByText("Red aléatoire")).toBeInTheDocument();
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
      "20 manches · durée non estimée · crédits non estimés",
    );
    expect(summary().queryByText("Estimation")).not.toBeInTheDocument();
  });
});

describe("launch", () => {
  it("starts the match with the configuration on the screen, then shows the Live screen", async () => {
    const { api, router } = await openNewMatch();

    await userEvent.click(launchButton());

    expect(
      await screen.findByRole("heading", { level: 1, name: "En direct" }),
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
      matchup: "Red IA contre Blue IA",
      choose: async () => {},
      red: DEFAULT_CONFIG.red,
      blue: DEFAULT_CONFIG.blue,
    },
    {
      matchup: "Red AI vs Blue runbook",
      choose: () =>
        userEvent.click(blue().getByRole("button", { name: "Référence" })),
      red: DEFAULT_CONFIG.red,
      blue: { kind: "runbook" },
    },
    {
      matchup: "random Red vs Blue AI",
      choose: () =>
        userEvent.click(red().getByRole("button", { name: "Référence" })),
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
    await user.click(screen.getByRole("button", { name: "Pod tué" }));
    await user.click(
      screen.getByRole("button", { name: "Mauvaise configuration" }),
    );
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

    expect(launchButton()).toHaveAccessibleName("Lancement du match…");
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
    expect(alert).toHaveTextContent("Un match est déjà en cours");
    expect(alert).toHaveTextContent(
      "L'arbitre joue un match à la fois. Suivez le match en cours sur l'écran En direct, ou lancez celui-ci une fois qu'il sera terminé.",
    );
    expect(alert).toHaveTextContent(
      "L'arbitre indique : a tournament is running",
    );
    expect(
      screen.getByText("POST /api/tournaments · HTTP 409 · tournament_running"),
    ).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/new-match");
    expect(launchButton()).toHaveAccessibleName("Lancer le match");
    expect(launchButton()).not.toHaveAttribute("aria-disabled");

    await user.click(
      screen.getByRole("link", { name: "Aller à l'écran En direct" }),
    );

    expect(
      await screen.findByRole("heading", { level: 1, name: "En direct" }),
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
    expect(alert).toHaveTextContent("La configuration a été refusée");
    expect(alert).toHaveTextContent(
      "Elle enfreint une règle de l'arbitre, indiquée ci-dessous.",
    );
    expect(alert).toHaveTextContent(
      "L'arbitre indique : faults must allow at least one kind of fault",
    );
    expect(
      screen.queryByRole("link", { name: /écran En direct/ }),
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
    expect(alert).toHaveTextContent("Pas de réponse de l'arbitre");
    expect(alert).toHaveTextContent(
      "La requête est peut-être passée malgré tout : vérifiez l'écran En direct avant de la renvoyer.",
    );
    expect(
      screen.getByRole("link", { name: "Vérifier l'écran En direct" }),
    ).toHaveAttribute("href", "/live");
    expect(
      screen.queryByRole("button", { name: "Réessayer" }),
    ).not.toBeInTheDocument();
    // A creation is never retried behind the user's back.
    expect(sent(api)).toHaveLength(1);
  });

  it("shows any other failure with the shared error state", async () => {
    const user = userEvent.setup();
    await openNewMatch({ create: answer.refereeError("internal") });

    await user.click(launchButton());

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "L'arbitre a échoué",
    );
    expect(
      screen.queryByRole("link", { name: /écran En direct/ }),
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
      "La connexion « Crédits API du forfait » est indisponible sur l'arbitre : choisissez-en une autre.";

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
      screen.getByRole("radio", { name: "Session Claude Code (claude -p)" }),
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
      "Autorisez au moins une panne.",
    );
    await user.click(launchButton());
    expect(sent(api)).toEqual([]);

    await user.click(screen.getByRole("button", { name: "Perte de paquets" }));

    expect(launchButton()).not.toHaveAttribute("aria-disabled");
  });

  it("waits for a number of rounds within the bounds", async () => {
    const user = userEvent.setup();
    await openNewMatch({
      catalogue: catalogueWith({ defaults: { rounds: 40 } }),
    });

    expect(launchButton()).toHaveAccessibleDescription(
      "Un match compte de 1 à 20 manches, pas 40.",
    );

    await user.click(screen.getByRole("button", { name: "20" }));

    expect(launchButton()).not.toHaveAttribute("aria-disabled");
    expect(launchButton()).not.toHaveAttribute("aria-describedby");
  });
});
