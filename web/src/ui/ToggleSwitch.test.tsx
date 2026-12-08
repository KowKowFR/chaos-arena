import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ToggleSwitch } from "./ToggleSwitch.tsx";
import css from "./ToggleSwitch.module.css?raw";
import styles from "./ToggleSwitch.module.css";

/** Declarations of the first rule whose selector is exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  return start === -1 ? "" : css.slice(start, css.indexOf("}", start));
}

describe("ToggleSwitch", () => {
  it("draws the state inside a control, hidden from assistive technology", () => {
    render(
      <button type="button" aria-pressed="true">
        <ToggleSwitch on />
        Pod killed
      </button>,
    );

    const button = screen.getByRole("button", { name: "Pod killed" });
    const track = button.firstElementChild;
    expect(track).toHaveAttribute("aria-hidden", "true");
    expect(track).toHaveClass(styles.track, styles.on);
  });

  it("is off without `on`", () => {
    const { container } = render(<ToggleSwitch on={false} />);

    expect(container.firstElementChild).toHaveClass(styles.track);
    expect(container.firstElementChild).not.toHaveClass(styles.on);
  });

  // jsdom paints nothing: these pin the numbers of design/DESIGN.md §4; the
  // rendering is a manual browser check.
  it("follows design/DESIGN.md §4: 30 x 18 track, 14 px knob, green when on, 12 px slide", () => {
    const track = rule(".track");
    const knob = rule(".knob");

    expect(track).toContain("width: 30px");
    expect(track).toContain("height: 18px");
    expect(track).toContain("border-radius: 999px");
    expect(track).toContain("background: var(--bd)");
    expect(rule(".on")).toContain("background: var(--gr)");
    expect(knob).toContain("width: 14px");
    expect(knob).toContain("height: 14px");
    expect(knob).toContain("transition: transform 0.35s var(--ease-out)");
    expect(rule(".on .knob")).toContain("transform: translateX(12px)");
  });
});
