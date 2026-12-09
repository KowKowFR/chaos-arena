import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createBrowserRouter, matchRoutes } from "react-router";
import { RouterProvider } from "react-router/dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fakeApi, sampleAnswers } from "../api/fakeApi.ts";
import { messages } from "../i18n/index.ts";
import { apiWrapper, renderApp } from "../test/renderApp.tsx";
import { paths, replayPath, resultsPath } from "./paths.ts";
import { routes } from "./routes.tsx";

const heading = (name: string) =>
  screen.findByRole("heading", { level: 1, name });
// The Home page is titled by its hero, not by its screen name.
const HOME_HEADING = `${messages.home.hero.titleLead} ${messages.home.hero.titleNext} ${messages.home.hero.verbs[0]}`;
const mainNav = () => screen.getByRole("navigation", { name: "Principale" });
const navLink = (name: string) => within(mainNav()).getByRole("link", { name });

// What only the sidebar has, and what only the top navigation has.
const sidebarMarker = () => screen.queryByText("Cluster prêt");
const topNavMarker = () =>
  screen.queryByRole("link", { name: "Lancer un match" });

beforeEach(() => {
  document.title = "";
});

describe("routes", () => {
  it.each([
    { path: "/", title: HOME_HEADING, tab: "Chaos Arena" },
    { path: "/brand", title: "Charte", tab: "Charte · Chaos Arena" },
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
    { path: "/new-match", title: "Nouveau match" },
    { path: "/live", title: "En direct" },
    { path: "/results", title: "Résultats" },
    { path: "/results/4", title: "Résultats" },
    { path: "/replay", title: "Replay" },
    { path: "/replay/round-05", title: "Replay" },
    { path: "/usage", title: "Consommation" },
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

      expect(await heading("Page introuvable")).toBeInTheDocument();
      expect(document.title).toBe("Page introuvable · Chaos Arena");

      await userEvent.click(
        screen.getByRole("link", { name: "Retour à l'accueil" }),
      );
      expect(await heading(HOME_HEADING)).toBeInTheDocument();
    },
  );

  it("renders exactly one main landmark holding the screen", async () => {
    renderApp("/live");

    const title = await heading("En direct");
    expect(screen.getByRole("main")).toContainElement(title);
  });

  it("shows the layout at once, before the code of the screen has loaded", () => {
    renderApp("/usage");

    expect(navLink("Consommation")).toBeInTheDocument();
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

    expect(await heading("Consommation")).toBeInTheDocument();
    expect(navLink("Consommation")).toHaveAttribute("aria-current", "page");

    router.dispose();
    window.history.replaceState(null, "", "/");
  });
});

describe("sidebar navigation", () => {
  it.each([
    { link: "Nouveau match", title: "Nouveau match", path: "/new-match" },
    { link: "En direct", title: "En direct", path: "/live" },
    { link: "Tournois", title: "Résultats", path: "/results" },
    { link: "Replays", title: "Replay", path: "/replay" },
    { link: "Consommation", title: "Consommation", path: "/usage" },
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
    await heading("En direct");

    const current = () =>
      within(mainNav())
        .getAllByRole("link")
        .filter((link) => link.getAttribute("aria-current") === "page")
        .map((link) => link.textContent);

    expect(current()).toEqual(["En direct"]);

    await userEvent.click(navLink("Consommation"));
    await heading("Consommation");

    expect(current()).toEqual(["Consommation"]);
  });

  it.each([
    { path: "/results/4", link: "Tournois" },
    { path: "/replay/round-05", link: "Replays" },
  ])("marks $link at $path", async ({ path, link }) => {
    renderApp(path);
    await screen.findByRole("heading", { level: 1 });

    expect(navLink(link)).toHaveAttribute("aria-current", "page");
  });

  it("goes back to Home through the logo", async () => {
    renderApp("/live");
    await heading("En direct");

    await userEvent.click(screen.getByRole("link", { name: "Chaos Arena" }));

    expect(await heading(HOME_HEADING)).toBeInTheDocument();
    expect(topNavMarker()).toBeInTheDocument();
  });
});

describe("top navigation", () => {
  it.each([
    { link: "En direct", title: "En direct", path: "/live" },
    { link: "Tournois", title: "Résultats", path: "/results" },
    { link: "Consommation", title: "Consommation", path: "/usage" },
    { link: "Lancer un match", title: "Nouveau match", path: "/new-match" },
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
    expect(navLink("Charte")).not.toHaveAttribute("aria-current");

    await userEvent.click(navLink("Charte"));

    expect(await heading("Charte")).toBeInTheDocument();
    expect(navLink("Charte")).toHaveAttribute("aria-current", "page");

    await userEvent.click(screen.getByRole("link", { name: "Chaos Arena" }));

    expect(await heading(HOME_HEADING)).toBeInTheDocument();
  });
});

describe("keyboard and focus", () => {
  it("offers the skip link first; it moves focus to the content, not the URL", async () => {
    const user = userEvent.setup();
    renderApp("/live");
    await heading("En direct");

    await user.tab();
    const skip = screen.getByRole("link", { name: "Aller au contenu" });
    expect(skip).toHaveFocus();

    await user.keyboard("{Enter}");

    expect(screen.getByRole("main")).toHaveFocus();
    expect(window.location.hash).toBe("");
  });

  it("reaches every sidebar control with Tab, in visual order", async () => {
    const user = userEvent.setup();
    renderApp("/live");
    await heading("En direct");

    const visited: (string | null)[] = [];
    for (let stop = 0; stop < 8; stop += 1) {
      await user.tab();
      visited.push(document.activeElement?.textContent ?? null);
    }

    expect(visited).toEqual([
      "Aller au contenu",
      "Chaos Arena",
      "Nouveau match",
      "En direct",
      "Tournois",
      "Replays",
      "Consommation",
      "Mode sombre",
    ]);
  });

  it("follows a link with Enter and moves focus to the new screen", async () => {
    const user = userEvent.setup();
    renderApp("/live");
    await heading("En direct");

    navLink("Consommation").focus();
    await user.keyboard("{Enter}");

    expect(await heading("Consommation")).toBeInTheDocument();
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
    await heading("En direct");
    scrollTo.mockClear();

    await userEvent.click(navLink("Consommation"));
    await heading("Consommation");

    expect(scrollTo).toHaveBeenCalledWith(0, 0);
    scrollTo.mockRestore();
  });
});
