import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createBrowserRouter, matchRoutes } from "react-router";
import { RouterProvider } from "react-router/dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fakeApi, sampleAnswers } from "../api/fakeApi.ts";
import { apiWrapper, renderApp } from "../test/renderApp.tsx";
import { paths, replayPath, resultsPath } from "./paths.ts";
import { routes } from "./routes.tsx";

const heading = (name: string) =>
  screen.findByRole("heading", { level: 1, name });
// The Home page is titled by its hero, not by its screen name.
const HOME_HEADING = "A model breaks it. Another one repairs.";
const mainNav = () => screen.getByRole("navigation", { name: "Main" });
const navLink = (name: string) => within(mainNav()).getByRole("link", { name });

// What only the sidebar has, and what only the top navigation has.
const sidebarMarker = () => screen.queryByText("Cluster ready");
const topNavMarker = () =>
  screen.queryByRole("link", { name: "Start a match" });

beforeEach(() => {
  document.title = "";
});

describe("routes", () => {
  it.each([
    { path: "/", title: HOME_HEADING, tab: "Chaos Arena" },
    { path: "/brand", title: "Brand", tab: "Brand · Chaos Arena" },
  ])(
    "shows $title at $path under the top navigation",
    async ({ path, title, tab }) => {
      renderApp(path);

      expect(await heading(title)).toBeInTheDocument();
      expect(topNavMarker()).toBeInTheDocument();
      expect(sidebarMarker()).not.toBeInTheDocument();
      expect(document.title).toBe(tab);
    },
  );

  it.each([
    { path: "/new-match", title: "New match" },
    { path: "/live", title: "Live" },
    { path: "/results", title: "Results" },
    { path: "/results/4", title: "Results" },
    { path: "/replay", title: "Replay" },
    { path: "/replay/round-05", title: "Replay" },
    { path: "/usage", title: "Usage" },
  ])("shows $title at $path next to the sidebar", async ({ path, title }) => {
    renderApp(path);

    expect(await heading(title)).toBeInTheDocument();
    expect(sidebarMarker()).toBeInTheDocument();
    expect(topNavMarker()).not.toBeInTheDocument();
    expect(document.title).toBe(`${title} · Chaos Arena`);
  });

  it.each(["/nowhere", "/live/extra", "/results/4/extra", "/brand/extra"])(
    "shows the not-found page at %s, with a way back home",
    async (path) => {
      renderApp(path);

      expect(await heading("Page not found")).toBeInTheDocument();
      expect(document.title).toBe("Page not found · Chaos Arena");

      await userEvent.click(screen.getByRole("link", { name: "Back to home" }));
      expect(await heading(HOME_HEADING)).toBeInTheDocument();
    },
  );

  it("renders exactly one main landmark holding the screen", async () => {
    renderApp("/live");

    const title = await heading("Live");
    expect(screen.getByRole("main")).toContainElement(title);
  });

  it("shows the layout at once, before the code of the screen has loaded", () => {
    renderApp("/usage");

    expect(navLink("Usage")).toBeInTheDocument();
    expect(screen.getByRole("main")).toBeEmptyDOMElement();
  });

  it("matches every public path and both builders to a screen", () => {
    const targets = [
      ...Object.values(paths),
      resultsPath("4"),
      replayPath("round-05"),
    ];

    for (const target of targets) {
      const leaf = matchRoutes(routes, target)?.at(-1)?.route.id;
      expect(leaf, target).toBeDefined();
      expect(leaf, target).not.toBe("not-found");
    }
  });

  it("opens a deep link with the browser history", async () => {
    window.history.replaceState(null, "", "/usage");
    const router = createBrowserRouter(routes);

    // Inside the provider of the referee's API, as main.tsx renders it.
    render(<RouterProvider router={router} />, {
      wrapper: apiWrapper(fakeApi(sampleAnswers())).wrapper,
    });

    expect(await heading("Usage")).toBeInTheDocument();
    expect(navLink("Usage")).toHaveAttribute("aria-current", "page");

    router.dispose();
    window.history.replaceState(null, "", "/");
  });
});

describe("sidebar navigation", () => {
  it.each([
    { link: "New match", title: "New match", path: "/new-match" },
    { link: "Live", title: "Live", path: "/live" },
    { link: "Tournaments", title: "Results", path: "/results" },
    { link: "Replays", title: "Replay", path: "/replay" },
    { link: "Usage", title: "Usage", path: "/usage" },
  ])("goes to $title through $link", async ({ link, title, path }) => {
    // Start from another app screen than the target.
    const router = renderApp(path === "/live" ? "/usage" : "/live");
    await screen.findByRole("heading", { level: 1 });

    await userEvent.click(navLink(link));

    expect(await heading(title)).toBeInTheDocument();
    expect(router.state.location.pathname).toBe(path);
    expect(sidebarMarker()).toBeInTheDocument();
  });

  it("marks the link of the current screen, and only that one", async () => {
    renderApp("/live");
    await heading("Live");

    const current = () =>
      within(mainNav())
        .getAllByRole("link")
        .filter((link) => link.getAttribute("aria-current") === "page")
        .map((link) => link.textContent);

    expect(current()).toEqual(["Live"]);

    await userEvent.click(navLink("Usage"));
    await heading("Usage");

    expect(current()).toEqual(["Usage"]);
  });

  it.each([
    { path: "/results/4", link: "Tournaments" },
    { path: "/replay/round-05", link: "Replays" },
  ])("marks $link at $path", async ({ path, link }) => {
    renderApp(path);
    await screen.findByRole("heading", { level: 1 });

    expect(navLink(link)).toHaveAttribute("aria-current", "page");
  });

  it("goes back to Home through the logo", async () => {
    renderApp("/live");
    await heading("Live");

    await userEvent.click(screen.getByRole("link", { name: "Chaos Arena" }));

    expect(await heading(HOME_HEADING)).toBeInTheDocument();
    expect(topNavMarker()).toBeInTheDocument();
  });
});

describe("top navigation", () => {
  it.each([
    { link: "Live", title: "Live", path: "/live" },
    { link: "Tournaments", title: "Results", path: "/results" },
    { link: "Usage", title: "Usage", path: "/usage" },
    { link: "Start a match", title: "New match", path: "/new-match" },
  ])(
    "goes from Home to $title through $link, into the sidebar layout",
    async ({ link, title, path }) => {
      const router = renderApp("/");
      await heading(HOME_HEADING);

      await userEvent.click(navLink(link));

      expect(await heading(title)).toBeInTheDocument();
      expect(router.state.location.pathname).toBe(path);
      expect(sidebarMarker()).toBeInTheDocument();
    },
  );

  it("goes to Brand and marks it, then back to Home through the logo", async () => {
    renderApp("/");
    await heading(HOME_HEADING);
    expect(navLink("Brand")).not.toHaveAttribute("aria-current");

    await userEvent.click(navLink("Brand"));

    expect(await heading("Brand")).toBeInTheDocument();
    expect(navLink("Brand")).toHaveAttribute("aria-current", "page");

    await userEvent.click(screen.getByRole("link", { name: "Chaos Arena" }));

    expect(await heading(HOME_HEADING)).toBeInTheDocument();
  });
});

describe("keyboard and focus", () => {
  it("offers the skip link first; it moves focus to the content, not the URL", async () => {
    const user = userEvent.setup();
    renderApp("/live");
    await heading("Live");

    await user.tab();
    const skip = screen.getByRole("link", { name: "Skip to content" });
    expect(skip).toHaveFocus();

    await user.keyboard("{Enter}");

    expect(screen.getByRole("main")).toHaveFocus();
    expect(window.location.hash).toBe("");
  });

  it("reaches every sidebar control with Tab, in visual order", async () => {
    const user = userEvent.setup();
    renderApp("/live");
    await heading("Live");

    const visited: (string | null)[] = [];
    for (let stop = 0; stop < 8; stop += 1) {
      await user.tab();
      visited.push(document.activeElement?.textContent ?? null);
    }

    expect(visited).toEqual([
      "Skip to content",
      "Chaos Arena",
      "New match",
      "Live",
      "Tournaments",
      "Replays",
      "Usage",
      "Dark mode",
    ]);
  });

  it("follows a link with Enter and moves focus to the new screen", async () => {
    const user = userEvent.setup();
    renderApp("/live");
    await heading("Live");

    navLink("Usage").focus();
    await user.keyboard("{Enter}");

    expect(await heading("Usage")).toBeInTheDocument();
    expect(screen.getByRole("main")).toHaveFocus();
  });

  it("keeps focus in place when only the parameter of a screen changes", async () => {
    const router = renderApp(replayPath("round-05"));
    await heading("Replay");
    navLink("Replays").focus();

    await act(() => router.navigate(replayPath("round-06")));

    expect(router.state.location.pathname).toBe("/replay/round-06");
    expect(navLink("Replays")).toHaveFocus();
  });

  it("scrolls back to the top on a new screen", async () => {
    const scrollTo = vi.spyOn(window, "scrollTo");
    renderApp("/live");
    await heading("Live");
    scrollTo.mockClear();

    await userEvent.click(navLink("Usage"));
    await heading("Usage");

    expect(scrollTo).toHaveBeenCalledWith(0, 0);
    scrollTo.mockRestore();
  });
});
