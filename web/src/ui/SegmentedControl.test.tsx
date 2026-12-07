import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { SegmentedControl } from "./SegmentedControl.tsx";
import styles from "./SegmentedControl.module.css";

const rounds = [
  { value: 5, label: "5" },
  { value: 10, label: "10" },
  { value: 20, label: "20" },
];

/** The control with its state, as a screen uses it. */
function Rounds({ onChange }: { onChange?: (value: number) => void }) {
  const [value, setValue] = useState(20);
  return (
    <SegmentedControl
      label="Rounds"
      options={rounds}
      value={value}
      onChange={(next) => {
        setValue(next);
        onChange?.(next);
      }}
    />
  );
}

const segment = (name: string) => screen.getByRole("button", { name });
const pressed = () =>
  screen
    .getAllByRole("button")
    .filter((button) => button.getAttribute("aria-pressed") === "true")
    .map((button) => button.textContent);

describe("SegmentedControl", () => {
  it("is a named group of real buttons, one per option, in order", () => {
    render(<Rounds />);

    const group = screen.getByRole("group", { name: "Rounds" });
    const buttons = within(group).getAllByRole("button");

    expect(buttons.map((button) => button.textContent)).toEqual([
      "5",
      "10",
      "20",
    ]);
    for (const button of buttons) {
      expect(button).toHaveAttribute("type", "button");
      expect(button).toHaveAttribute("aria-pressed");
    }
  });

  it("marks the active segment, and only that one, as pressed", () => {
    render(<Rounds />);

    expect(segment("20")).toHaveAttribute("aria-pressed", "true");
    expect(segment("5")).toHaveAttribute("aria-pressed", "false");
    expect(segment("10")).toHaveAttribute("aria-pressed", "false");
  });

  it("switches with a click and reports the new value", async () => {
    const onChange = vi.fn();
    render(<Rounds onChange={onChange} />);

    await userEvent.click(segment("10"));

    expect(onChange).toHaveBeenCalledExactlyOnceWith(10);
    expect(pressed()).toEqual(["10"]);
  });

  it("changes nothing when the pressed segment is activated again", async () => {
    const onChange = vi.fn();
    render(<Rounds onChange={onChange} />);

    await userEvent.click(segment("20"));

    expect(onChange).not.toHaveBeenCalled();
    expect(pressed()).toEqual(["20"]);
  });

  it("reaches every segment with Tab and activates with Enter or Space", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Rounds onChange={onChange} />);

    await user.tab();
    expect(segment("5")).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(pressed()).toEqual(["5"]);

    await user.tab();
    expect(segment("10")).toHaveFocus();
    await user.keyboard(" ");
    expect(pressed()).toEqual(["10"]);

    await user.tab();
    expect(segment("20")).toHaveFocus();
    expect(onChange.mock.calls).toEqual([[5], [10]]);
  });

  it("offers a wider size and a mono face for numbers", () => {
    render(
      <SegmentedControl
        label="Rounds"
        options={rounds}
        value={20}
        onChange={() => {}}
        size="md"
        mono
      />,
    );

    expect(segment("20")).toHaveClass(styles.md, styles.mono);
    expect(segment("20")).not.toHaveClass(styles.sm);
  });
});
