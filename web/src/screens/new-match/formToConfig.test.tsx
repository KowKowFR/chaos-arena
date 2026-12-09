import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { ModelCatalogue, TournamentConfig } from "../../types/index.ts";
import { ConnectionCard } from "./ConnectionCard.tsx";
import { useMatchForm } from "./matchFormContext.ts";
import { MatchFormProvider } from "./MatchFormProvider.tsx";
import { RulesCard } from "./RulesCard.tsx";
import { SideCard } from "./SideCard.tsx";
import { catalogueWith, sampleCatalogue } from "./testing.ts";
import { toTournamentConfig } from "./tournamentConfig.ts";

// What the launch button does with the form: read it from the provider and
// turn it into the configuration to submit. This stand-in shows that
// configuration, so the tests can follow a choice from the controls to the
// object that is sent.
function SubmittedConfig() {
  const { form, catalogue } = useMatchForm();
  return <output>{JSON.stringify(toTournamentConfig(form, catalogue))}</output>;
}

function renderForm(catalogue: ModelCatalogue = sampleCatalogue()) {
  render(
    <MatchFormProvider catalogue={catalogue}>
      <SideCard side="red" />
      <SideCard side="blue" />
      <ConnectionCard />
      <RulesCard />
      <SubmittedConfig />
    </MatchFormProvider>,
  );
}

const config = (): TournamentConfig =>
  JSON.parse(screen.getByRole("status").textContent ?? "");
const red = () => within(screen.getByRole("region", { name: "Red · attaque" }));
const blue = () =>
  within(screen.getByRole("region", { name: "Blue · défense" }));

describe("choices made on the screen, as the tournament configuration", () => {
  it("starts from the default configuration of the catalogue", () => {
    renderForm();

    expect(config()).toEqual(sampleCatalogue().default_config);
  });

  it("follows the model picked on each side and the connection", async () => {
    renderForm();

    await userEvent.click(
      red().getByRole("radio", { name: "Claude Fable 5.2" }),
    );
    await userEvent.click(
      blue().getByRole("radio", { name: "Claude Haiku 5.5" }),
    );
    await userEvent.click(
      screen.getByRole("radio", { name: "Session Claude Code (claude -p)" }),
    );

    expect(config()).toMatchObject({
      red: {
        kind: "ai",
        model: "claude-fable-5-2",
        connection: "claude_code_session",
      },
      blue: {
        kind: "ai",
        model: "claude-haiku-5-5",
        connection: "claude_code_session",
      },
    });
  });

  it("plays the local model on Ollama, then gives each side its pick back", async () => {
    renderForm(catalogueWith({ available: { local_ollama: true } }));

    await userEvent.click(
      screen.getByRole("radio", { name: "Ollama en local" }),
    );

    expect(config()).toMatchObject({
      red: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
      blue: { kind: "ai", model: "llama3.3", connection: "local_ollama" },
    });

    await userEvent.click(
      screen.getByRole("radio", { name: "Crédits API du forfait" }),
    );

    expect(config()).toMatchObject({
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    });
  });

  // The three matchups a tournament compares (ROADMAP.md M6-02), each
  // reached from the defaults.
  it("builds Red AI vs Blue runbook", async () => {
    renderForm();

    await userEvent.click(blue().getByRole("button", { name: "Référence" }));

    expect(config()).toMatchObject({
      red: {
        kind: "ai",
        model: "claude-sonnet-5-5",
        connection: "api_credits",
      },
      blue: { kind: "runbook" },
    });
  });

  it("builds random Red vs Blue AI", async () => {
    renderForm();

    await userEvent.click(red().getByRole("button", { name: "Référence" }));

    expect(config()).toMatchObject({
      red: { kind: "random", seed: null },
      blue: { kind: "ai", model: "claude-opus-5-5", connection: "api_credits" },
    });
  });

  it("comes back to Red AI vs Blue AI with the models picked before", async () => {
    renderForm();
    await userEvent.click(
      red().getByRole("radio", { name: "Claude Haiku 5.5" }),
    );
    await userEvent.click(red().getByRole("button", { name: "Référence" }));
    expect(config().red).toEqual({ kind: "random", seed: null });

    await userEvent.click(red().getByRole("button", { name: "IA" }));

    expect(config()).toMatchObject({
      red: { kind: "ai", model: "claude-haiku-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    });
  });

  it("follows the rounds and the faults", async () => {
    renderForm();

    await userEvent.click(screen.getByRole("button", { name: "10" }));
    await userEvent.click(screen.getByRole("button", { name: "Pod tué" }));
    await userEvent.click(
      screen.getByRole("button", { name: "Service arrêté" }),
    );

    expect(config()).toMatchObject({
      rounds: 10,
      faults: [
        "network_latency",
        "packet_loss",
        "http_error",
        "cpu_stress",
        "memory_stress",
        "bad_config",
      ],
      max_round_duration_ms: 600_000,
      blue_budget: { tool_calls: 30, actions: 4 },
    });
  });

  it("refuses a section rendered outside the provider", () => {
    // React reports the error it rethrows; keep the test output quiet.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => {});

    expect(() => render(<ConnectionCard />)).toThrow(/MatchFormProvider/);

    consoleError.mockRestore();
  });
});
