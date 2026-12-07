import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ConnectionCard } from "./ConnectionCard.tsx";
import { useMatchForm } from "./matchFormContext.ts";
import { MatchFormProvider } from "./MatchFormProvider.tsx";
import { SideCard } from "./SideCard.tsx";
import {
  toTournamentConfig,
  type TournamentConfig,
} from "./tournamentConfig.ts";

// What the launch button will do with the form (M5-07): read it from the
// provider and turn it into the configuration to submit. This stand-in
// shows that configuration, so the tests can follow a choice from the
// controls to the object that is sent.
function SubmittedConfig() {
  const { form } = useMatchForm();
  return <output>{JSON.stringify(toTournamentConfig(form))}</output>;
}

function renderForm() {
  render(
    <MatchFormProvider>
      <SideCard side="red" />
      <SideCard side="blue" />
      <ConnectionCard />
      <SubmittedConfig />
    </MatchFormProvider>,
  );
}

const config = (): TournamentConfig =>
  JSON.parse(screen.getByRole("status").textContent ?? "");
const red = () => within(screen.getByRole("region", { name: "Red · attack" }));
const blue = () =>
  within(screen.getByRole("region", { name: "Blue · defence" }));

describe("choices made on the screen, as the tournament configuration", () => {
  it("starts from the defaults", () => {
    renderForm();

    expect(config()).toEqual({
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
      connection: "api_credits",
    });
  });

  it("follows the model picked on each side and the connection mode", async () => {
    renderForm();

    await userEvent.click(
      red().getByRole("radio", { name: "Claude Fable 5.2" }),
    );
    await userEvent.click(
      blue().getByRole("radio", { name: "Local model (Ollama)" }),
    );
    await userEvent.click(
      screen.getByRole("radio", { name: "Claude Code session (claude -p)" }),
    );

    expect(config()).toEqual({
      red: { kind: "ai", model: "claude-fable-5-2" },
      blue: { kind: "ai", model: "ollama" },
      connection: "claude_code_session",
    });
  });

  // The three matchups a tournament compares (ROADMAP.md M6-02), each
  // reached from the defaults.
  it("builds Red AI vs Blue runbook", async () => {
    renderForm();

    await userEvent.click(blue().getByRole("button", { name: "Baseline" }));

    expect(config()).toMatchObject({
      red: { kind: "ai", model: "claude-sonnet-5-5" },
      blue: { kind: "baseline", baseline: "runbook" },
    });
  });

  it("builds random Red vs Blue AI", async () => {
    renderForm();

    await userEvent.click(red().getByRole("button", { name: "Baseline" }));

    expect(config()).toMatchObject({
      red: { kind: "baseline", baseline: "random" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
    });
  });

  it("comes back to Red AI vs Blue AI with the models picked before", async () => {
    renderForm();
    await userEvent.click(
      red().getByRole("radio", { name: "Claude Haiku 5.5" }),
    );
    await userEvent.click(red().getByRole("button", { name: "Baseline" }));
    expect(config().red).toEqual({ kind: "baseline", baseline: "random" });

    await userEvent.click(red().getByRole("button", { name: "AI" }));

    expect(config()).toMatchObject({
      red: { kind: "ai", model: "claude-haiku-5-5" },
      blue: { kind: "ai", model: "claude-opus-5-5" },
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
