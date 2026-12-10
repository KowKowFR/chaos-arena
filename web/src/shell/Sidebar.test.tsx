import { render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import { Sidebar } from "./Sidebar.tsx";

/** The text of an element without the decorative hint of a sidebar link. */
function visibleName(element: Element | null): string | null {
  if (element === null) {
    return null;
  }
  const hint = element.querySelector("span[aria-hidden='true']");
  const text = element.textContent ?? "";
  return hint === null ? text : text.replace(hint.textContent ?? "", "");
}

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
      .map((link) => [visibleName(link), link.getAttribute("href")]);

    expect(links).toEqual([
      ["Lancer un match", "/new-match"],
      ["Match en direct", "/live"],
      ["Classement", "/results"],
      ["Revoir une manche", "/replay"],
      ["Coûts", "/usage"],
      ["Attaques et parades", "/#attacks"],
      ["Lexique", "/#glossary"],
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

    expect(sidebar.getByRole("link", { name: "Coûts" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(
      sidebar.getByRole("link", { name: "Match en direct" }),
    ).not.toHaveAttribute("aria-current");
  });

  it("ends with the cluster status, flagged as sample data, and the labelled theme toggle", () => {
    const sidebar = renderSidebar();

    expect(sidebar.getByText("Appli de démo")).toBeInTheDocument();
    expect(sidebar.getByText("Le terrain de jeu des IA")).toBeInTheDocument();
    expect(sidebar.getByText("Données d'exemple")).toBeInTheDocument();
    expect(
      sidebar.getByRole("button", { name: "Mode sombre" }),
    ).toBeInTheDocument();
  });
});
