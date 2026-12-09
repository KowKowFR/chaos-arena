import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import {
  answer,
  fakeApi,
  sampleAnswers,
  type AnswerSpec,
} from "../../api/fakeApi.ts";
import { renderApp } from "../../test/renderApp.tsx";
import type { ModelCatalogue } from "../../types/index.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

// The screen follows the model catalogue of the referee (GET /api/models):
// no form without it, and the models and connections it lists, available or
// not.

function open(models: AnswerSpec) {
  const api = fakeApi({ ...sampleAnswers(), models });
  renderApp("/new-match", { api });
  return api;
}

async function openWith(catalogue: ModelCatalogue) {
  open(answer.json(catalogue));
  await screen.findByRole("region", { name: "Red · attaque" });
}

const form = () => screen.queryByRole("region", { name: "Red · attaque" });
const region = (name: string) => within(screen.getByRole("region", { name }));
const red = () => region("Red · attaque");
const blue = () => region("Blue · défense");
const connection = () => region("Connexion Claude");

describe("New match, before the catalogue is there", () => {
  it("says it is loading, under the title, and shows no form yet", async () => {
    open(answer.pending());

    expect(
      await screen.findByRole("heading", { level: 1, name: "Nouveau match" }),
    ).toBeInTheDocument();
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Chargement des modèles et des connexions…",
    );
    expect(form()).not.toBeInTheDocument();
  });

  it("says the referee is not reachable instead of a form, and recovers with Try again", async () => {
    const unreachable = answer.unreachable();
    const api = open([
      unreachable,
      unreachable,
      unreachable,
      answer.json(sampleCatalogue()),
    ]);

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("L'arbitre est injoignable");
    expect(form()).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Lancer le match" }),
    ).not.toBeInTheDocument();
    // The policy of the API layer: two retries before the error shows.
    expect(api.requestsTo("models")).toHaveLength(3);

    await userEvent.click(screen.getByRole("button", { name: "Réessayer" }));

    expect(
      await screen.findByRole("region", { name: "Red · attaque" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(api.requestsTo("models")).toHaveLength(4);
  });

  it("says the referee does not serve the catalogue, without a retry that cannot help", async () => {
    const api = open(
      answer.refereeError("not_found", { message: "no route GET /api/models" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Introuvable");
    expect(alert).toHaveTextContent(
      "L'arbitre indique : no route GET /api/models",
    );
    expect(
      screen.getByText("GET /api/models · HTTP 404 · not_found"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Réessayer" }),
    ).not.toBeInTheDocument();
    expect(form()).not.toBeInTheDocument();
    expect(api.requestsTo("models")).toHaveLength(1);
  });
});

describe("New match, with the catalogue", () => {
  it("lists the models of the catalogue, under their id", async () => {
    await openWith(sampleCatalogue());

    expect(
      red()
        .getAllByRole("radio")
        .map((radio) => radio.getAttribute("value")),
    ).toEqual([
      "claude-opus-5-5",
      "claude-sonnet-5-5",
      "claude-haiku-5-5",
      "claude-fable-5-2",
      "llama3.3",
    ]);
  });

  it("lists a model this build does not know, with its name and speed only", async () => {
    const catalogue = sampleCatalogue();
    await openWith({
      ...catalogue,
      models: [
        ...catalogue.models,
        {
          id: "claude-nova-6",
          name: "Claude Nova 6",
          connections: ["api_credits"],
          speed: "fast",
          round_cost_as_red_micro_usd: null,
          round_cost_as_blue_micro_usd: null,
        },
      ],
    });

    expect(
      blue().getByRole("radio", { name: "Claude Nova 6" }),
    ).toHaveAccessibleDescription("Vitesse 3 sur 3");
  });

  it("keeps a connection the referee cannot use, disabled, with the reason", async () => {
    await openWith(sampleCatalogue());

    const ollama = connection().getByRole("radio", { name: "Ollama en local" });
    expect(ollama).toBeDisabled();
    expect(ollama).toHaveAccessibleDescription(
      "Aucun compte requis. Pratique pour développer sans rien dépenser. Indisponible sur l'arbitre",
    );
    expect(
      connection().getByRole("radio", { name: "Crédits API du forfait" }),
    ).toBeEnabled();
    expect(
      connection().getByRole("radio", {
        name: "Session Claude Code (claude -p)",
      }),
    ).toBeEnabled();
  });

  it("follows the referee when it switches a connection off", async () => {
    await openWith(
      catalogueWith({ available: { claude_code_session: false } }),
    );

    const session = connection().getByRole("radio", {
      name: "Session Claude Code (claude -p)",
    });
    expect(connection().getAllByRole("radio")).toHaveLength(3);
    expect(session).toBeDisabled();

    await userEvent.click(session);

    expect(
      connection().getByRole("radio", { name: "Crédits API du forfait" }),
    ).toBeChecked();
  });

  it("keeps the models the connection does not offer, disabled, with the reason", async () => {
    await openWith(sampleCatalogue());

    for (const side of [red(), blue()]) {
      const local = side.getByRole("radio", { name: "Local model (Ollama)" });
      expect(local).toBeDisabled();
      expect(local).toHaveAccessibleDescription(
        /Non proposé sur Crédits API du forfait/,
      );
      expect(
        side.getByRole("radio", { name: "Claude Opus 5.5" }),
      ).toBeEnabled();
    }
  });

  it("plays the local model on Ollama and gives each side its model back after", async () => {
    await openWith(catalogueWith({ available: { local_ollama: true } }));

    await userEvent.click(connection().getByText("Ollama en local"));

    for (const side of [red(), blue()]) {
      expect(
        side.getByRole("radio", { name: "Local model (Ollama)" }),
      ).toBeChecked();
      expect(
        side.getByRole("radio", { name: "Claude Opus 5.5" }),
      ).toHaveAccessibleDescription(/Non proposé sur Ollama en local/);
      expect(
        side.getByRole("radio", { name: "Claude Opus 5.5" }),
      ).toBeDisabled();
    }

    await userEvent.click(connection().getByText("Crédits API du forfait"));

    expect(
      red().getByRole("radio", { name: "Claude Sonnet 5.5" }),
    ).toBeChecked();
    expect(
      blue().getByRole("radio", { name: "Claude Opus 5.5" }),
    ).toBeChecked();
  });

  it("says the account is not connected when the referee cannot use the default connection", async () => {
    await openWith(catalogueWith({ available: { api_credits: false } }));

    expect(connection().getByText("Non connecté")).toBeInTheDocument();
    expect(connection().queryByText("Compte connecté")).not.toBeInTheDocument();

    await userEvent.click(
      connection().getByText("Session Claude Code (claude -p)"),
    );

    expect(connection().getByText("Compte connecté")).toBeInTheDocument();
  });

  it("starts from another default configuration of the referee", async () => {
    await openWith(
      catalogueWith({
        defaults: {
          red: { kind: "random", seed: null },
          blue: {
            kind: "ai",
            model: "claude-haiku-5-5",
            connection: "claude_code_session",
          },
        },
      }),
    );

    expect(red().getByRole("button", { name: "Référence" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(
      blue().getByRole("radio", { name: "Claude Haiku 5.5" }),
    ).toBeChecked();
    expect(
      connection().getByRole("radio", {
        name: "Session Claude Code (claude -p)",
      }),
    ).toBeChecked();

    await userEvent.click(red().getByRole("button", { name: "IA" }));

    expect(red().getByRole("radio", { name: "Claude Opus 5.5" })).toBeChecked();
  });
});
