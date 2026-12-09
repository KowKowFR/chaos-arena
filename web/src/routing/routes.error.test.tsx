import { screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderApp } from "../test/renderApp.tsx";

// A screen that throws while rendering.
vi.mock("../screens/usage/UsagePage.tsx", () => ({
  UsagePage: () => {
    throw new Error("render failed");
  },
}));

// A screen whose code cannot be loaded.
vi.mock("../screens/live/LivePage.tsx", () => {
  throw new Error("chunk failed to load");
});

beforeEach(() => {
  // React and the router both report the error; keep the test output clean.
  vi.spyOn(console, "error").mockImplementation(() => {});
});

describe("routes, when a screen fails", () => {
  it.each([
    { path: "/usage", failure: "throws while rendering" },
    { path: "/live", failure: "cannot be loaded" },
  ])("shows the error page when the screen $failure", async ({ path }) => {
    renderApp(path);

    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Une erreur est survenue",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Recharger la page" }),
    ).toBeInTheDocument();
  });
});
