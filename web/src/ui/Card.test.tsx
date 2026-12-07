import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Card } from "./Card.tsx";
import styles from "./Card.module.css";

describe("Card", () => {
  it("renders a plain block around its content by default", () => {
    render(<Card data-testid="card">Content</Card>);

    const card = screen.getByTestId("card");
    expect(card.tagName).toBe("DIV");
    expect(card).toHaveTextContent("Content");
    expect(card).toHaveClass(styles.card);
    expect(card).not.toHaveClass(styles.elevated);
  });

  it("becomes a named region as a labelled section", () => {
    render(
      <Card as="section" aria-labelledby="rules-title">
        <h2 id="rules-title">Rules</h2>
      </Card>,
    );

    expect(screen.getByRole("region", { name: "Rules" }).tagName).toBe(
      "SECTION",
    );
  });

  it("keeps the class of the caller next to its own, and the shadow when elevated", () => {
    render(
      <Card elevated className="padded" data-testid="card">
        Content
      </Card>,
    );

    expect(screen.getByTestId("card")).toHaveClass(
      styles.card,
      styles.elevated,
      "padded",
    );
  });
});
