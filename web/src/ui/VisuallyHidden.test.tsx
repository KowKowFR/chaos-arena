import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { VisuallyHidden } from "./VisuallyHidden.tsx";
import styles from "./VisuallyHidden.module.css";
import css from "./VisuallyHidden.module.css?raw";

describe("VisuallyHidden", () => {
  it("keeps its text in the accessibility tree", () => {
    render(
      <button type="button">
        <VisuallyHidden>Reveal the answer sheet</VisuallyHidden>
      </button>,
    );

    const button = screen.getByRole("button", {
      name: "Reveal the answer sheet",
    });
    expect(button.firstElementChild?.tagName).toBe("SPAN");
    expect(button.firstElementChild).toHaveClass(styles.hidden);
  });

  it("renders the element it is asked for, with its id", () => {
    render(
      <VisuallyHidden as="h1" id="screen-name">
        Live
      </VisuallyHidden>,
    );

    const heading = screen.getByRole("heading", { level: 1, name: "Live" });
    expect(heading).toHaveAttribute("id", "screen-name");
    expect(heading).toHaveClass(styles.hidden);
  });

  it("clips the text instead of removing it from the page", () => {
    // jsdom paints nothing: this only pins the technique. `display: none` or
    // `visibility: hidden` would hide the text from screen readers too.
    expect(css).toContain("clip-path: inset(50%)");
    expect(css).toContain("position: absolute");
    expect(css).not.toContain("display: none");
    expect(css).not.toContain("visibility: hidden");
  });
});
