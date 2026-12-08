import { cleanup, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { renderApp } from "../test/renderApp.tsx";
import { answer, fakeApi, sampleAnswers } from "./fakeApi.ts";

// The Usage screen, replaced by a reader of the API layer: what is tested
// here is the provider in the real shell (routes, layout, screen loaded on
// demand), not the screen.
vi.mock("../screens/usage/UsagePage.tsx", async () => {
  const { useUsage } = await import("./queries.ts");
  const { QueryView } = await import("./QueryView.tsx");
  return {
    UsagePage: () => (
      <QueryView query={useUsage({ period: "month" })}>
        {(report) => <h1>Usage of the {report.period}</h1>}
      </QueryView>
    ),
  };
});

describe("the API layer in the app", () => {
  it("serves the screens of the real shell", async () => {
    const api = fakeApi(sampleAnswers());

    renderApp("/usage", { api });

    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Usage of the month",
      }),
    ).toBeInTheDocument();
    expect(screen.getByText("Cluster ready")).toBeInTheDocument();
    expect(api.requests.map((request) => request.url)).toEqual([
      "/api/usage?period=month",
    ]);
  });

  it("shows the failure inside the layout, as any screen would", async () => {
    renderApp("/usage", { api: fakeApi({ usage: answer.unreachable() }) });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The referee is not reachable",
    );
    expect(screen.getByText("Cluster ready")).toBeInTheDocument();
  });

  it("names the missing answer when a test gives none", async () => {
    renderApp("/usage");

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "fakeApi: no answer for GET /api/usage?period=month",
    );
  });

  it("gives every render a client of its own", async () => {
    renderApp("/usage", { api: fakeApi(sampleAnswers()) });
    await screen.findByRole("heading", {
      level: 1,
      name: "Usage of the month",
    });
    cleanup();

    const api = fakeApi({ usage: answer.refereeError("internal") });
    renderApp("/usage", { api });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The referee failed",
    );
    expect(api.requests.length).toBeGreaterThan(0);
  });
});
