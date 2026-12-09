import { act, render, screen } from "@testing-library/react";
import { createMemoryRouter, Link, type RouteObject } from "react-router";
import { RouterProvider } from "react-router/dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppLayout } from "../shell/AppLayout.tsx";
import { ErrorPage } from "./ErrorPage.tsx";
import { RootLayout } from "./RootLayout.tsx";

function Broken(): never {
  throw new Error("screen failed");
}

// Same shape as the real route tree, with screens that are already loaded.
const tree: RouteObject[] = [
  {
    Component: RootLayout,
    ErrorBoundary: ErrorPage,
    children: [
      {
        Component: AppLayout,
        children: [
          {
            id: "one",
            path: "/one/:step?",
            handle: { title: "One" },
            element: <Link to="/two">Go to two</Link>,
          },
          { id: "two", path: "/two", element: <h1>Two</h1> },
          { id: "broken", path: "/broken", Component: Broken },
        ],
      },
    ],
  },
];

function renderTree(path: string) {
  const router = createMemoryRouter(tree, { initialEntries: [path] });
  render(<RouterProvider router={router} />);
  return router;
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("RootLayout", () => {
  it("leaves focus alone on the first screen", () => {
    renderTree("/one");

    expect(screen.getByRole("link", { name: "Go to two" })).toBeVisible();
    expect(document.body).toHaveFocus();
  });

  it("moves focus to the main content when the screen changes", async () => {
    const router = renderTree("/one");

    await act(() => router.navigate("/two"));

    expect(screen.getByRole("main")).toHaveFocus();
    expect(screen.getByRole("main")).toHaveTextContent("Two");
  });

  it("does not scroll while moving focus, so a restored position survives", async () => {
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    const router = renderTree("/one");

    await act(() => router.navigate("/two"));

    expect(focus).toHaveBeenCalledExactlyOnceWith({ preventScroll: true });
  });

  it("keeps focus in place when the same screen gets another parameter", async () => {
    const router = renderTree("/one");
    const link = screen.getByRole("link", { name: "Go to two" });
    link.focus();

    await act(() => router.navigate("/one/2"));

    expect(link).toHaveFocus();
  });

  it("names the document after the screen, or after the product alone", async () => {
    const router = renderTree("/one");
    expect(document.title).toBe("One · Chaos Arena");

    await act(() => router.navigate("/two"));

    expect(document.title).toBe("Chaos Arena");
  });
});

describe("ErrorPage", () => {
  it("replaces a screen that throws, with two ways out", () => {
    // React and the router both report the error; keep the test output clean.
    vi.spyOn(console, "error").mockImplementation(() => {});

    renderTree("/broken");

    expect(
      screen.getByRole("heading", {
        level: 1,
        name: "Une erreur est survenue",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Recharger la page" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Retour à l'accueil" }),
    ).toHaveAttribute("href", "/");
  });
});
