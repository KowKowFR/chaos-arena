import { render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it } from "vitest";
import { TopNav } from "./TopNav.tsx";

function renderTopNav(path = "/") {
  render(
    <MemoryRouter initialEntries={[path]}>
      <TopNav />
    </MemoryRouter>,
  );
  return within(screen.getByRole("banner"));
}

describe("TopNav", () => {
  it("links the logo to Home", () => {
    const header = renderTopNav();

    expect(header.getByRole("link", { name: "Chaos Arena" })).toHaveAttribute(
      "href",
      "/",
    );
  });

  it("holds the items of the design in order: links, theme toggle, primary action", () => {
    const header = renderTopNav();
    const nav = header.getByRole("navigation", { name: "Main" });

    const controls = Array.from(nav.querySelectorAll("a, button")).map(
      (control) => [
        control.textContent || control.getAttribute("aria-label"),
        control.getAttribute("href"),
      ],
    );

    expect(controls).toEqual([
      ["Live", "/live"],
      ["Tournaments", "/results"],
      ["Usage", "/usage"],
      ["Brand", "/brand"],
      ["Dark theme", null],
      ["Start a match", "/new-match"],
    ]);
  });

  it("shows a decorative live dot on Live only", () => {
    const header = renderTopNav();

    const dot = header
      .getByRole("link", { name: "Live" })
      .querySelector(".ca-live");
    expect(dot).toHaveAttribute("aria-hidden", "true");
    expect(
      header.getByRole("link", { name: "Usage" }).querySelector(".ca-live"),
    ).toBeNull();
  });

  it("marks nothing on Home", () => {
    const home = renderTopNav("/");
    for (const link of home.getAllByRole("link")) {
      // The logo points to Home but is not a navigation item.
      expect(link).not.toHaveAttribute("aria-current");
    }
  });

  it("marks Brand on the Brand page", () => {
    const header = renderTopNav("/brand");

    expect(header.getByRole("link", { name: "Brand" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });
});
