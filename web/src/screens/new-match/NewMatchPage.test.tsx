import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { answer, fakeApi, sampleAnswers } from "../../api/fakeApi.ts";
import { renderApp } from "../../test/renderApp.tsx";
import type { ModelCatalogue } from "../../types/index.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

const MODELS = [
  "Claude Opus 5.5",
  "Claude Sonnet 5.5",
  "Claude Haiku 5.5",
  "Claude Fable 5.2",
  "Local model (Ollama)",
];

const API_NOTE = /^Recommandé pour l'arène/;
const SESSION_NOTE = /^Simple à mettre en place, mais un tournoi de 20 manches/;
const OLLAMA_NOTE = /^Utile en développement/;

/**
 * Opens the screen inside the real shell, with a referee that serves
 * `catalogue`, and waits for the form.
 */
async function openNewMatch(catalogue: ModelCatalogue = sampleCatalogue()) {
  const api = fakeApi({ ...sampleAnswers(), models: answer.json(catalogue) });
  renderApp("/new-match", { api });
  await screen.findByRole("region", { name: "Red · attaque" });
}

/** A catalogue where the referee can use every connection. */
const everyConnection = () =>
  catalogueWith({ available: { local_ollama: true } });

const red = () => within(screen.getByRole("region", { name: "Red · attaque" }));
const blue = () =>
  within(screen.getByRole("region", { name: "Blue · défense" }));
const connection = () =>
  within(screen.getByRole("region", { name: "Connexion Claude" }));

type Region = ReturnType<typeof red>;

const radioCount = (region: Region) => region.getAllByRole("radio").length;
/** Titles of the checked radio buttons of a region. */
const selected = (region: Region) =>
  region
    .getAllByRole("radio", { checked: true })
    .map(
      (radio) =>
        document.getElementById(radio.getAttribute("aria-labelledby") ?? "")
          ?.textContent,
    );
const kind = (region: Region, name: "IA" | "Référence") =>
  region.getByRole("button", { name });

describe("NewMatchPage", () => {
  it("shows the screen name as the page heading, above its tagline", async () => {
    await openNewMatch();

    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    expect(screen.getByText("Composer l'affiche")).toBeInTheDocument();
    expect(
      screen.getByText(
        "Choisissez le cerveau de chaque camp, la connexion Claude et les règles.",
      ),
    ).toBeInTheDocument();
  });

  it("opens on Red = Sonnet 5.5 and Blue = Opus 5.5, both played by an AI", async () => {
    await openNewMatch();

    for (const side of [red(), blue()]) {
      expect(kind(side, "IA")).toHaveAttribute("aria-pressed", "true");
      expect(kind(side, "Référence")).toHaveAttribute("aria-pressed", "false");
      expect(radioCount(side)).toBe(5);
    }
    expect(selected(red())).toEqual(["Claude Sonnet 5.5"]);
    expect(selected(blue())).toEqual(["Claude Opus 5.5"]);
  });

  it("lists the five models on each side, with their label, description and speed", async () => {
    await openNewMatch();

    for (const side of [red(), blue()]) {
      for (const model of MODELS) {
        expect(side.getByRole("radio", { name: model })).toBeInTheDocument();
      }
    }
    expect(
      blue().getByRole("radio", { name: "Claude Opus 5.5" }),
    ).toHaveAccessibleDescription(
      "Recommandé pour Blue Le plus fiable pour les investigations en plusieurs étapes Vitesse 1 sur 3",
    );
    expect(
      red().getByRole("radio", { name: "Claude Haiku 5.5" }),
    ).toHaveAccessibleDescription(
      "Le plus rapide Répond en quelques secondes, raisonnement plus court Vitesse 3 sur 3",
    );
    expect(
      red().getByRole("radio", { name: "Local model (Ollama)" }),
    ).toHaveAccessibleDescription(
      "Hors ligne Gratuit, mais appels d'outils moins fiables Non proposé sur Crédits API du forfait Vitesse 1 sur 3",
    );
  });

  it("names the controls of each side after the side", async () => {
    await openNewMatch();

    expect(red().getByRole("group", { name: "Joueur Red" })).toContainElement(
      kind(red(), "IA"),
    );
    expect(blue().getByRole("group", { name: "Joueur Blue" })).toContainElement(
      kind(blue(), "Référence"),
    );
    expect(
      red().getByRole("radiogroup", { name: "Red · attaque Modèle" }),
    ).toBeInTheDocument();
    expect(
      blue().getByRole("radiogroup", { name: "Blue · défense Modèle" }),
    ).toBeInTheDocument();
  });

  it("explains what the AI of each side does", async () => {
    await openNewMatch();

    expect(
      red().getByText(
        "Une IA choisit la panne qui fera le plus mal et justifie son choix.",
      ),
    ).toBeInTheDocument();
    expect(
      blue().getByText(
        "L'agent d'astreinte évalué : il enquête par appels d'outils et rend un diagnostic.",
      ),
    ).toBeInTheDocument();
  });

  it("picks a model with the mouse, on one side only", async () => {
    await openNewMatch();

    await userEvent.click(red().getByText("Claude Fable 5.2"));

    expect(selected(red())).toEqual(["Claude Fable 5.2"]);
    expect(selected(blue())).toEqual(["Claude Opus 5.5"]);
  });

  it("picks a model with the keyboard: Tab to the list, arrows to move", async () => {
    const user = userEvent.setup();
    await openNewMatch();

    kind(blue(), "Référence").focus();
    await user.tab();
    expect(
      blue().getByRole("radio", { name: "Claude Opus 5.5" }),
    ).toHaveFocus();

    await user.keyboard("{ArrowDown}{ArrowDown}");
    expect(
      blue().getByRole("radio", { name: "Claude Haiku 5.5" }),
    ).toHaveFocus();
    expect(selected(blue())).toEqual(["Claude Haiku 5.5"]);

    await user.keyboard("{ArrowUp}");
    expect(selected(blue())).toEqual(["Claude Sonnet 5.5"]);
    expect(selected(red())).toEqual(["Claude Sonnet 5.5"]);

    // The list is one Tab stop: the next one is the connection card.
    await user.tab();
    expect(
      connection().getByRole("radio", { name: "Crédits API du forfait" }),
    ).toHaveFocus();
  });

  it("switches Red to its baseline: the random Red replaces the model list", async () => {
    await openNewMatch();

    await userEvent.click(kind(red(), "Référence"));

    expect(kind(red(), "Référence")).toHaveAttribute("aria-pressed", "true");
    expect(kind(red(), "IA")).toHaveAttribute("aria-pressed", "false");
    expect(selected(red())).toEqual(["Red aléatoire"]);
    expect(radioCount(red())).toBe(1);
    expect(
      red().getByRole("radio", { name: "Red aléatoire" }),
    ).toHaveAccessibleDescription("Référence Tire une panne au hasard");
    expect(
      red().getByRole("radiogroup", {
        name: "Red · attaque Adversaire de référence",
      }),
    ).toBeInTheDocument();
    expect(
      red().getByText(
        "Adversaire de référence pour mesurer l'apport de Red IA.",
      ),
    ).toBeInTheDocument();
    // Blue is untouched.
    expect(kind(blue(), "IA")).toHaveAttribute("aria-pressed", "true");
    expect(radioCount(blue())).toBe(5);
  });

  it("switches Blue to its baseline: the runbook replaces the model list", async () => {
    await openNewMatch();

    await userEvent.click(kind(blue(), "Référence"));

    expect(selected(blue())).toEqual(["Blue runbook"]);
    expect(
      blue().getByRole("radio", { name: "Blue runbook" }),
    ).toHaveAccessibleDescription("Référence Script à règles fixes, sans IA");
    expect(
      blue().getByText(
        "Adversaire de référence pour mesurer l'apport de Blue IA.",
      ),
    ).toBeInTheDocument();
    expect(radioCount(red())).toBe(5);
  });

  it("restores the model of a side when it goes back to AI", async () => {
    await openNewMatch();
    await userEvent.click(red().getByText("Claude Haiku 5.5"));

    await userEvent.click(kind(red(), "Référence"));
    await userEvent.click(kind(red(), "IA"));

    expect(radioCount(red())).toBe(5);
    expect(selected(red())).toEqual(["Claude Haiku 5.5"]);
  });

  it("switches a side with the keyboard", async () => {
    const user = userEvent.setup();
    await openNewMatch();

    kind(red(), "IA").focus();
    await user.tab();
    expect(kind(red(), "Référence")).toHaveFocus();
    await user.keyboard("{Enter}");

    expect(selected(red())).toEqual(["Red aléatoire"]);
    expect(kind(red(), "Référence")).toHaveFocus();
  });

  it("opens on the recommended connection mode and its note", async () => {
    await openNewMatch();

    expect(
      connection()
        .getAllByRole("radio")
        .map((radio) => radio.getAttribute("value")),
    ).toEqual(["api_credits", "claude_code_session", "local_ollama"]);
    expect(selected(connection())).toEqual(["Crédits API du forfait"]);
    expect(connection().getByText(API_NOTE)).toBeInTheDocument();
    expect(connection().queryByText(SESSION_NOTE)).not.toBeInTheDocument();
    expect(connection().queryByText(OLLAMA_NOTE)).not.toBeInTheDocument();
  });

  it("describes each connection mode", async () => {
    await openNewMatch(everyConnection());

    expect(
      connection().getByRole("radio", { name: "Crédits API du forfait" }),
    ).toHaveAccessibleDescription(
      "Max et Ultra incluent des crédits API mensuels (100 $ sur Max). Clé API Console liée au forfait.",
    );
    expect(
      connection().getByRole("radio", {
        name: "Session Claude Code (claude -p)",
      }),
    ).toHaveAccessibleDescription(
      "Connecté avec votre compte : chaque appel compte dans les limites du forfait (session de 5 heures et hebdomadaire).",
    );
    expect(
      connection().getByRole("radio", { name: "Ollama en local" }),
    ).toHaveAccessibleDescription(
      "Aucun compte requis. Pratique pour développer sans rien dépenser.",
    );
  });

  it("changes the note with the connection mode, by mouse and by keyboard", async () => {
    const user = userEvent.setup();
    await openNewMatch(everyConnection());

    await user.click(connection().getByText("Ollama en local"));
    expect(selected(connection())).toEqual(["Ollama en local"]);
    expect(connection().getByText(OLLAMA_NOTE)).toBeInTheDocument();
    expect(connection().queryByText(API_NOTE)).not.toBeInTheDocument();

    await user.keyboard("{ArrowLeft}");
    expect(selected(connection())).toEqual(["Session Claude Code (claude -p)"]);
    expect(connection().getByText(SESSION_NOTE)).toBeInTheDocument();
    expect(connection().queryByText(OLLAMA_NOTE)).not.toBeInTheDocument();
  });

  it("announces the note when it changes", async () => {
    await openNewMatch();

    expect(connection().getByText(API_NOTE)).toHaveAttribute(
      "aria-live",
      "polite",
    );
  });

  it("says the account is connected when the referee can use the connection", async () => {
    await openNewMatch();

    expect(connection().getByText("Compte connecté")).toBeInTheDocument();
    expect(
      connection().queryByText("Données d'exemple"),
    ).not.toBeInTheDocument();
  });

  it("keeps the choices of the sides when the connection mode changes", async () => {
    await openNewMatch();
    await userEvent.click(kind(blue(), "Référence"));
    await userEvent.click(red().getByText("Claude Haiku 5.5"));

    await userEvent.click(
      connection().getByText("Session Claude Code (claude -p)"),
    );

    expect(selected(blue())).toEqual(["Blue runbook"]);
    expect(selected(red())).toEqual(["Claude Haiku 5.5"]);
  });
});
