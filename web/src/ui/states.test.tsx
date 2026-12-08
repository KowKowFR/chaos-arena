import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import cardStyles from "./Card.module.css";
import { EmptyState } from "./EmptyState.tsx";
import { ErrorState } from "./ErrorState.tsx";
import { LoadingState } from "./LoadingState.tsx";
import { StaleNotice } from "./StaleNotice.tsx";
import states from "./states.module.css?raw";

describe("LoadingState", () => {
  it("says what is loading in a polite live region", () => {
    render(<LoadingState label="Loading the results…" />);

    expect(screen.getByRole("status")).toHaveTextContent(
      "Loading the results…",
    );
  });

  it("sits on a card of its own, or inside one", () => {
    const { container, rerender } = render(<LoadingState label="Loading…" />);
    expect(container.firstElementChild).toHaveClass(cardStyles.card);

    rerender(<LoadingState label="Loading…" variant="inline" />);
    expect(container.firstElementChild).not.toHaveClass(cardStyles.card);
  });
});

describe("EmptyState", () => {
  it("is a heading and a sentence, not a live region", () => {
    render(
      <EmptyState title="No round played yet" text="Start a match to see one.">
        <a href="/new-match">Start a match</a>
      </EmptyState>,
    );

    expect(
      screen.getByRole("heading", { level: 2, name: "No round played yet" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Start a match to see one.")).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Start a match" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("takes the heading level of where it sits", () => {
    const { rerender } = render(<EmptyState title="Nothing" titleAs="h3" />);
    expect(screen.getByRole("heading", { level: 3 })).toHaveTextContent(
      "Nothing",
    );

    rerender(<EmptyState title="Nothing" titleAs="p" />);
    expect(screen.queryByRole("heading")).not.toBeInTheDocument();
  });
});

describe("ErrorState", () => {
  function renderError(busy = false, onClick = vi.fn()) {
    return render(
      <ErrorState
        title="The referee is not reachable"
        text="Check that it is running."
        quote="The referee says: shutting down"
        details={["GET /api/models · HTTP 502"]}
        action={{
          label: "Try again",
          onClick,
          busy,
          busyLabel: "Trying again…",
        }}
      >
        <a href="/">Back to home</a>
      </ErrorState>,
    );
  }

  it("announces the title, the text and the quote, and nothing else", () => {
    renderError();

    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent(
      "The referee is not reachableCheck that it is running.The referee says: shutting down",
    );
    expect(
      within(alert).getByRole("heading", {
        level: 2,
        name: "The referee is not reachable",
      }),
    ).toBeInTheDocument();
    expect(screen.getByText("GET /api/models · HTTP 502")).toBeInTheDocument();
    expect(alert).not.toHaveTextContent("HTTP 502");
    expect(within(alert).queryByRole("button")).not.toBeInTheDocument();
  });

  it("offers its action and its other ways out", async () => {
    const onClick = vi.fn();
    renderError(false, onClick);

    await userEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(onClick).toHaveBeenCalledOnce();
    expect(
      screen.getByRole("link", { name: "Back to home" }),
    ).toBeInTheDocument();
  });

  it("keeps a busy button in place and focused, and ignores clicks on it", async () => {
    const onClick = vi.fn();
    const { rerender } = renderError(false, onClick);
    const button = screen.getByRole("button", { name: "Try again" });
    button.focus();

    rerender(
      <ErrorState
        title="The referee is not reachable"
        text="Check that it is running."
        action={{
          label: "Try again",
          onClick,
          busy: true,
          busyLabel: "Trying again…",
        }}
      />,
    );
    await userEvent.click(button);

    expect(button).toHaveFocus();
    expect(button).toHaveAccessibleName("Trying again…");
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(onClick).not.toHaveBeenCalled();
  });
});

describe("StaleNotice", () => {
  it("says politely that the data on screen is old, with its action", async () => {
    const onClick = vi.fn();
    render(
      <StaleNotice
        text="The referee is not reachable. Showing what was loaded at 14:07."
        action={{ label: "Try again", onClick }}
      />,
    );

    expect(screen.getByRole("status")).toHaveTextContent(
      "The referee is not reachable. Showing what was loaded at 14:07.",
    );
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(onClick).toHaveBeenCalledOnce();
  });
});

describe("the stylesheet of the states", () => {
  it("takes every color from the design tokens", () => {
    expect(states).not.toMatch(/#[0-9a-f]{3,8}\b/i);
    expect(states).not.toMatch(/rgba?\(|hsla?\(/);
  });
});
