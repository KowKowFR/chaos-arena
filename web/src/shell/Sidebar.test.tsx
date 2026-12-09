import { render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import { Sidebar } from "./Sidebar.tsx";

function renderSidebar(path = "/live") {
  render(
    <MemoryRouter initialEntries={[path]}>
      <Sidebar />
    </MemoryRouter>,
  );
  return within(screen.getByRole("banner"));
}

describe("Sidebar", () => {
  it("links the logo to Home", () => {
    const sidebar = renderSidebar();

    expect(sidebar.getByRole("link", { name: "Chaos Arena" })).toHaveAttribute(
      "href",
      "/",
    );
  });

  it("lists the app screens in the order of the design, as real links", () => {
    const sidebar = renderSidebar();
    const nav = sidebar.getByRole("navigation", { name: "Principale" });

    const links = within(nav)
      .getAllByRole("link")
      .map((link) => [link.textContent, link.getAttribute("href")]);

    expect(links).toEqual([
      ["Nouveau match", "/new-match"],
      ["En direct", "/live"],
      ["Tournois", "/results"],
      ["Replays", "/replay"],
      ["Consommation", "/usage"],
    ]);
  });

  it("gives every item a decorative icon", () => {
    const sidebar = renderSidebar();
    const nav = sidebar.getByRole("navigation", { name: "Principale" });

    for (const link of within(nav).getAllByRole("link")) {
      expect(link.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
    }
  });

  it("marks only the current screen", () => {
    const sidebar = renderSidebar("/usage");

    expect(sidebar.getByRole("link", { name: "Consommation" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(
      sidebar.getByRole("link", { name: "En direct" }),
    ).not.toHaveAttribute("aria-current");
  });

  it("ends with the cluster status, flagged as sample data, and the labelled theme toggle", () => {
    const sidebar = renderSidebar();

    expect(sidebar.getByText("Cluster prêt")).toBeInTheDocument();
    expect(sidebar.getByText("k3d · arena · SLO au vert")).toBeInTheDocument();
    expect(sidebar.getByText("Données d'exemple")).toBeInTheDocument();
    expect(
      sidebar.getByRole("button", { name: "Mode sombre" }),
    ).toBeInTheDocument();
  });
});
