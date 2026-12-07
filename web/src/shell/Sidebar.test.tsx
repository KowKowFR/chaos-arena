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
    const nav = sidebar.getByRole("navigation", { name: "Main" });

    const links = within(nav)
      .getAllByRole("link")
      .map((link) => [link.textContent, link.getAttribute("href")]);

    expect(links).toEqual([
      ["New match", "/new-match"],
      ["Live", "/live"],
      ["Tournaments", "/results"],
      ["Replays", "/replay"],
      ["Usage", "/usage"],
    ]);
  });

  it("gives every item a decorative icon", () => {
    const sidebar = renderSidebar();
    const nav = sidebar.getByRole("navigation", { name: "Main" });

    for (const link of within(nav).getAllByRole("link")) {
      expect(link.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
    }
  });

  it("marks only the current screen", () => {
    const sidebar = renderSidebar("/usage");

    expect(sidebar.getByRole("link", { name: "Usage" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(sidebar.getByRole("link", { name: "Live" })).not.toHaveAttribute(
      "aria-current",
    );
  });

  it("ends with the cluster status, flagged as sample data, and the labelled theme toggle", () => {
    const sidebar = renderSidebar();

    expect(sidebar.getByText("Cluster ready")).toBeInTheDocument();
    expect(sidebar.getByText("k3d · arena · SLO green")).toBeInTheDocument();
    expect(sidebar.getByText("Sample data")).toBeInTheDocument();
    expect(
      sidebar.getByRole("button", { name: "Dark mode" }),
    ).toBeInTheDocument();
  });
});
