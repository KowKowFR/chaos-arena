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

const API_NOTE = /^Recommended for the arena/;
const SESSION_NOTE = /^Easy to set up, but a 20-round tournament/;
const OLLAMA_NOTE = /^Useful in development/;

/**
 * Opens the screen inside the real shell, with a referee that serves
 * `catalogue`, and waits for the form.
 */
async function openNewMatch(catalogue: ModelCatalogue = sampleCatalogue()) {
  const api = fakeApi({ ...sampleAnswers(), models: answer.json(catalogue) });
  renderApp("/new-match", { api });
  await screen.findByRole("region", { name: "Red · attack" });
}

/** A catalogue where the referee can use every connection. */
const everyConnection = () =>
  catalogueWith({ available: { local_ollama: true } });

const red = () => within(screen.getByRole("region", { name: "Red · attack" }));
const blue = () =>
  within(screen.getByRole("region", { name: "Blue · defence" }));
const connection = () =>
  within(screen.getByRole("region", { name: "Claude connection" }));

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
const kind = (region: Region, name: "AI" | "Baseline") =>
  region.getByRole("button", { name });

describe("NewMatchPage", () => {
  it("shows the screen name as the page heading, above its tagline", async () => {
    await openNewMatch();

    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    expect(screen.getByText("Set up the matchup")).toBeInTheDocument();
    expect(
      screen.getByText(
        "Pick the brain of each side, the Claude connection and the rules.",
      ),
    ).toBeInTheDocument();
  });

  it("opens on Red = Sonnet 5.5 and Blue = Opus 5.5, both played by an AI", async () => {
    await openNewMatch();

    for (const side of [red(), blue()]) {
      expect(kind(side, "AI")).toHaveAttribute("aria-pressed", "true");
      expect(kind(side, "Baseline")).toHaveAttribute("aria-pressed", "false");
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
      "Recommended for Blue The most reliable for multi-step investigations Speed 1 of 3",
    );
    expect(
      red().getByRole("radio", { name: "Claude Haiku 5.5" }),
    ).toHaveAccessibleDescription(
      "Fastest Answers in a few seconds, shorter reasoning Speed 3 of 3",
    );
    expect(
      red().getByRole("radio", { name: "Local model (Ollama)" }),
    ).toHaveAccessibleDescription(
      "Offline Free, but less reliable tool calls Not offered on Plan API credits Speed 1 of 3",
    );
  });

  it("names the controls of each side after the side", async () => {
    await openNewMatch();

    expect(red().getByRole("group", { name: "Red player" })).toContainElement(
      kind(red(), "AI"),
    );
    expect(blue().getByRole("group", { name: "Blue player" })).toContainElement(
      kind(blue(), "Baseline"),
    );
    expect(
      red().getByRole("radiogroup", { name: "Red · attack Model" }),
    ).toBeInTheDocument();
    expect(
      blue().getByRole("radiogroup", { name: "Blue · defence Model" }),
    ).toBeInTheDocument();
  });

  it("explains what the AI of each side does", async () => {
    await openNewMatch();

    expect(
      red().getByText(
        "An AI picks the fault that will hurt the most and justifies its choice.",
      ),
    ).toBeInTheDocument();
    expect(
      blue().getByText(
        "The on-call agent under evaluation: it investigates through tool calls and files a diagnosis.",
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

    kind(blue(), "Baseline").focus();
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
      connection().getByRole("radio", { name: "Plan API credits" }),
    ).toHaveFocus();
  });

  it("switches Red to its baseline: the random Red replaces the model list", async () => {
    await openNewMatch();

    await userEvent.click(kind(red(), "Baseline"));

    expect(kind(red(), "Baseline")).toHaveAttribute("aria-pressed", "true");
    expect(kind(red(), "AI")).toHaveAttribute("aria-pressed", "false");
    expect(selected(red())).toEqual(["Random Red"]);
    expect(radioCount(red())).toBe(1);
    expect(
      red().getByRole("radio", { name: "Random Red" }),
    ).toHaveAccessibleDescription("Baseline Draws a fault at random");
    expect(
      red().getByRole("radiogroup", { name: "Red · attack Baseline opponent" }),
    ).toBeInTheDocument();
    expect(
      red().getByText("Baseline opponent to measure the value of Red AI."),
    ).toBeInTheDocument();
    // Blue is untouched.
    expect(kind(blue(), "AI")).toHaveAttribute("aria-pressed", "true");
    expect(radioCount(blue())).toBe(5);
  });

  it("switches Blue to its baseline: the runbook replaces the model list", async () => {
    await openNewMatch();

    await userEvent.click(kind(blue(), "Baseline"));

    expect(selected(blue())).toEqual(["Blue runbook"]);
    expect(
      blue().getByRole("radio", { name: "Blue runbook" }),
    ).toHaveAccessibleDescription("Baseline Fixed-rule script, no AI");
    expect(
      blue().getByText("Baseline opponent to measure the value of Blue AI."),
    ).toBeInTheDocument();
    expect(radioCount(red())).toBe(5);
  });

  it("restores the model of a side when it goes back to AI", async () => {
    await openNewMatch();
    await userEvent.click(red().getByText("Claude Haiku 5.5"));

    await userEvent.click(kind(red(), "Baseline"));
    await userEvent.click(kind(red(), "AI"));

    expect(radioCount(red())).toBe(5);
    expect(selected(red())).toEqual(["Claude Haiku 5.5"]);
  });

  it("switches a side with the keyboard", async () => {
    const user = userEvent.setup();
    await openNewMatch();

    kind(red(), "AI").focus();
    await user.tab();
    expect(kind(red(), "Baseline")).toHaveFocus();
    await user.keyboard("{Enter}");

    expect(selected(red())).toEqual(["Random Red"]);
    expect(kind(red(), "Baseline")).toHaveFocus();
  });

  it("opens on the recommended connection mode and its note", async () => {
    await openNewMatch();

    expect(
      connection()
        .getAllByRole("radio")
        .map((radio) => radio.getAttribute("value")),
    ).toEqual(["api_credits", "claude_code_session", "local_ollama"]);
    expect(selected(connection())).toEqual(["Plan API credits"]);
    expect(connection().getByText(API_NOTE)).toBeInTheDocument();
    expect(connection().queryByText(SESSION_NOTE)).not.toBeInTheDocument();
    expect(connection().queryByText(OLLAMA_NOTE)).not.toBeInTheDocument();
  });

  it("describes each connection mode", async () => {
    await openNewMatch(everyConnection());

    expect(
      connection().getByRole("radio", { name: "Plan API credits" }),
    ).toHaveAccessibleDescription(
      "Max and Ultra include monthly API credits ($100 on Max). Console API key linked to the plan.",
    );
    expect(
      connection().getByRole("radio", {
        name: "Claude Code session (claude -p)",
      }),
    ).toHaveAccessibleDescription(
      "Signed in with your account: every call counts against the plan limits (5-hour session and weekly).",
    );
    expect(
      connection().getByRole("radio", { name: "Local Ollama" }),
    ).toHaveAccessibleDescription(
      "No account needed. Handy for developing without spending anything.",
    );
  });

  it("changes the note with the connection mode, by mouse and by keyboard", async () => {
    const user = userEvent.setup();
    await openNewMatch(everyConnection());

    await user.click(connection().getByText("Local Ollama"));
    expect(selected(connection())).toEqual(["Local Ollama"]);
    expect(connection().getByText(OLLAMA_NOTE)).toBeInTheDocument();
    expect(connection().queryByText(API_NOTE)).not.toBeInTheDocument();

    await user.keyboard("{ArrowLeft}");
    expect(selected(connection())).toEqual(["Claude Code session (claude -p)"]);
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

    expect(connection().getByText("Account connected")).toBeInTheDocument();
    expect(connection().queryByText("Sample data")).not.toBeInTheDocument();
  });

  it("keeps the choices of the sides when the connection mode changes", async () => {
    await openNewMatch();
    await userEvent.click(kind(blue(), "Baseline"));
    await userEvent.click(red().getByText("Claude Haiku 5.5"));

    await userEvent.click(
      connection().getByText("Claude Code session (claude -p)"),
    );

    expect(selected(blue())).toEqual(["Blue runbook"]);
    expect(selected(red())).toEqual(["Claude Haiku 5.5"]);
  });
});
