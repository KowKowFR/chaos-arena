import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { answer, fakeApi, sampleAnswers } from "../../api/fakeApi.ts";
import { messages } from "../../i18n/index.ts";
import { renderApp } from "../../test/renderApp.tsx";
import type { ModelCatalogue } from "../../types/index.ts";
import { catalogueWith, sampleCatalogue } from "./testing.ts";

const FAULTS = [
  ["Pod tué", "PodChaos"],
  ["Latence réseau", "NetworkChaos delay"],
  ["Perte de paquets", "NetworkChaos loss"],
  ["Réponses en erreur", "HTTPChaos abort"],
  ["CPU saturé", "StressChaos CPU"],
  ["Mémoire saturée", "StressChaos mémoire"],
  ["Mauvaise configuration", "variable erronée"],
  ["Service arrêté", "replicas = 0"],
] as const;

const LAST_FAULT = "Au moins une panne reste autorisée.";

async function openRules(catalogue: ModelCatalogue = sampleCatalogue()) {
  const api = fakeApi({ ...sampleAnswers(), models: answer.json(catalogue) });
  renderApp("/new-match", { api });
  await screen.findByRole("region", { name: "Règles" });
}

const rules = () => within(screen.getByRole("region", { name: "Règles" }));
const rounds = () => within(rules().getByRole("group", { name: "Manches" }));
const faults = () =>
  within(rules().getByRole("group", { name: "Pannes autorisées pour Red" }));
const fault = (name: string) => faults().getByRole("button", { name });
const pressed = (group: ReturnType<typeof rounds>) =>
  group
    .getAllByRole("button", { pressed: true })
    .map((button) => button.textContent);

describe("rules of the New match screen", () => {
  it("offers 5, 10 and 20 rounds, and opens on the 20 of the default configuration", async () => {
    await openRules();

    expect(
      rounds()
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["5", "10", "20"]);
    expect(pressed(rounds())).toEqual(["20"]);
  });

  it("sets the rounds by mouse and by keyboard", async () => {
    const user = userEvent.setup();
    await openRules();

    await user.click(rounds().getByRole("button", { name: "5" }));
    expect(pressed(rounds())).toEqual(["5"]);

    await user.tab();
    expect(rounds().getByRole("button", { name: "10" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(pressed(rounds())).toEqual(["10"]);
  });

  it("shows another default number of rounds without pressing any choice", async () => {
    await openRules(catalogueWith({ defaults: { rounds: 3 } }));

    expect(rounds().queryAllByRole("button", { pressed: true })).toEqual([]);
  });

  it("swaps the roles of the two models when the switch is pressed, and says why the rounds must be even", async () => {
    const user = userEvent.setup();
    await openRules();
    const swap = rules().getByRole("button", {
      name: messages.newMatch.rules.alternateRoles.label,
    });

    expect(swap).toHaveAttribute("aria-pressed", "false");
    expect(swap).toHaveAccessibleDescription(
      messages.newMatch.rules.alternateRoles.description,
    );
    await user.click(swap);
    expect(swap).toHaveAttribute("aria-pressed", "true");

    await user.click(rounds().getByRole("button", { name: "5" }));
    expect(
      await screen.findByText(
        messages.newMatch.problems.alternateRolesOddRounds(5),
      ),
    ).toBeInTheDocument();
    await user.click(rounds().getByRole("button", { name: "10" }));
    expect(
      screen.queryByText(messages.newMatch.problems.alternateRolesOddRounds(5)),
    ).not.toBeInTheDocument();
  });

  it("shows the max round duration and Blue's budget of the default configuration, as text", async () => {
    await openRules();

    expect(rules().getByText("Durée max d'une manche")).toBeInTheDocument();
    expect(rules().getByText("10 min")).toBeInTheDocument();
    expect(rules().getByText("Budget de Blue")).toBeInTheDocument();
    expect(rules().getByText("30 appels · 4 actions")).toBeInTheDocument();
    // Not editable: the design has no control for them.
    expect(rules().queryByRole("textbox")).not.toBeInTheDocument();
    expect(rules().queryByRole("spinbutton")).not.toBeInTheDocument();
  });

  it("follows the rules of another default configuration", async () => {
    await openRules(
      catalogueWith({
        defaults: {
          max_round_duration_ms: 90_000,
          blue_budget: { tool_calls: 1, actions: 0 },
        },
      }),
    );

    expect(rules().getByText("90 s")).toBeInTheDocument();
    expect(rules().getByText("1 appel · 0 action")).toBeInTheDocument();
  });

  it("lists the eight faults, each named and described by its technique, all allowed", async () => {
    await openRules();

    expect(faults().getAllByRole("button")).toHaveLength(8);
    for (const [label, technique] of FAULTS) {
      expect(fault(label)).toHaveAttribute("aria-pressed", "true");
      expect(fault(label)).toHaveAccessibleDescription(technique);
    }
    expect(rules().getByText("8 / 8")).toBeInTheDocument();
    expect(rules().queryByText(LAST_FAULT)).not.toBeInTheDocument();
  });

  it("turns a fault off and on again, by mouse and by keyboard", async () => {
    const user = userEvent.setup();
    await openRules();

    await user.click(fault("Perte de paquets"));

    expect(fault("Perte de paquets")).toHaveAttribute("aria-pressed", "false");
    expect(rules().getByText("7 / 8")).toBeInTheDocument();

    fault("Perte de paquets").focus();
    await user.keyboard(" ");

    expect(fault("Perte de paquets")).toHaveAttribute("aria-pressed", "true");
    expect(rules().getByText("8 / 8")).toBeInTheDocument();
  });

  it("keeps the last fault allowed, and says why", async () => {
    const user = userEvent.setup();
    await openRules();
    for (const [label] of FAULTS.slice(1)) {
      await user.click(fault(label));
    }

    const last = fault("Pod tué");
    expect(rules().getByText("1 / 8")).toBeInTheDocument();
    expect(last).toHaveAttribute("aria-pressed", "true");
    expect(last).toHaveAttribute("aria-disabled", "true");
    expect(last).toHaveAccessibleDescription(`PodChaos ${LAST_FAULT}`);
    expect(rules().getByText(LAST_FAULT)).toHaveAttribute(
      "aria-live",
      "polite",
    );

    await user.click(last);
    last.focus();
    await user.keyboard("{Enter}");

    expect(last).toHaveAttribute("aria-pressed", "true");
    expect(last).toHaveFocus();

    await user.click(fault("Service arrêté"));

    expect(rules().getByText("2 / 8")).toBeInTheDocument();
    expect(last).not.toHaveAttribute("aria-disabled");
    expect(rules().queryByText(LAST_FAULT)).not.toBeInTheDocument();
  });

  it("opens on the faults the default configuration allows", async () => {
    await openRules(
      catalogueWith({ defaults: { faults: ["http_error", "pod_kill"] } }),
    );

    expect(
      faults()
        .getAllByRole("button", { pressed: true })
        .map((button) => button.getAttribute("aria-labelledby"))
        .map((id) => document.getElementById(id ?? "")?.textContent),
    ).toEqual(["Pod tué", "Réponses en erreur"]);
    expect(rules().getByText("2 / 8")).toBeInTheDocument();
  });
});
