import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { OptionGroup, type OptionItem } from "./OptionGroup.tsx";
import styles from "./OptionGroup.module.css";

type Pace = "slow" | "steady" | "fast";

const paces: OptionItem<Pace>[] = [
  {
    value: "slow",
    title: "Slow",
    badge: <b>Careful</b>,
    description: "Checks everything twice",
    trailing: <span>Speed 1 of 3</span>,
  },
  { value: "steady", title: "Steady", description: "A bit of both" },
  { value: "fast", title: "Fast" },
];

/** The group with its state, as a screen uses it. */
function Paces({
  onChange,
  ...props
}: {
  onChange?: (value: Pace) => void;
  accent?: "red" | "blue" | "neutral";
  layout?: "rows" | "cards";
}) {
  const [value, setValue] = useState<Pace>("steady");
  return (
    <>
      <button type="button">Before</button>
      <OptionGroup
        label="Pace"
        options={paces}
        value={value}
        onChange={(next) => {
          setValue(next);
          onChange?.(next);
        }}
        {...props}
      />
      <button type="button">After</button>
    </>
  );
}

const option = (name: string) => screen.getByRole("radio", { name });
const checked = () =>
  screen
    .getAllByRole<HTMLInputElement>("radio")
    .filter((radio) => radio.checked)
    .map((radio) => radio.value);

describe("OptionGroup", () => {
  it("is a named radio group with one radio button per option, in order", () => {
    render(<Paces />);

    const group = screen.getByRole("radiogroup", { name: "Pace" });

    expect(
      within(group)
        .getAllByRole("radio")
        .map((radio) => radio.getAttribute("value")),
    ).toEqual(["slow", "steady", "fast"]);
  });

  it("can take its name from visible text", () => {
    render(
      <>
        <h2 id="side">Red</h2>
        <p id="list">Model</p>
        <OptionGroup
          labelledBy="side list"
          options={paces}
          value="slow"
          onChange={() => {}}
        />
      </>,
    );

    expect(
      screen.getByRole("radiogroup", { name: "Red Model" }),
    ).toBeInTheDocument();
  });

  it("names each radio button by its title and describes it with the rest", () => {
    render(<Paces />);

    expect(option("Slow")).toHaveAccessibleDescription(
      "Careful Checks everything twice Speed 1 of 3",
    );
    expect(option("Steady")).toHaveAccessibleDescription("A bit of both");
    expect(option("Fast")).not.toHaveAttribute("aria-describedby");
  });

  it("wraps each radio button in a label, so the whole row is the target", () => {
    render(<Paces />);

    expect(option("Slow").closest("label")).toHaveTextContent(
      "Checks everything twice",
    );
  });

  it("checks the selected option only, and marks its row", () => {
    render(<Paces />);

    expect(checked()).toEqual(["steady"]);
    expect(option("Steady").closest("label")).toHaveClass(styles.selected);
    expect(option("Slow").closest("label")).not.toHaveClass(styles.selected);
  });

  it("selects an option with a click anywhere on its row", async () => {
    const onChange = vi.fn();
    render(<Paces onChange={onChange} />);

    await userEvent.click(screen.getByText("Checks everything twice"));

    expect(onChange).toHaveBeenCalledExactlyOnceWith("slow");
    expect(checked()).toEqual(["slow"]);
    expect(option("Slow").closest("label")).toHaveClass(styles.selected);
  });

  it("is one Tab stop, on the selected option", async () => {
    const user = userEvent.setup();
    render(<Paces />);

    await user.tab();
    expect(screen.getByRole("button", { name: "Before" })).toHaveFocus();
    await user.tab();
    expect(option("Steady")).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "After" })).toHaveFocus();
    await user.tab({ shift: true });
    expect(option("Steady")).toHaveFocus();
  });

  it("moves and selects with the arrow keys, wrapping at both ends", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Paces onChange={onChange} />);
    await user.tab();
    await user.tab();

    await user.keyboard("{ArrowDown}");
    expect(option("Fast")).toHaveFocus();
    expect(checked()).toEqual(["fast"]);

    await user.keyboard("{ArrowDown}");
    expect(option("Slow")).toHaveFocus();
    expect(checked()).toEqual(["slow"]);

    await user.keyboard("{ArrowUp}");
    expect(checked()).toEqual(["fast"]);

    await user.keyboard("{ArrowLeft}");
    expect(checked()).toEqual(["steady"]);

    await user.keyboard("{ArrowRight}");
    expect(checked()).toEqual(["fast"]);

    expect(onChange.mock.calls.map(([value]) => value)).toEqual([
      "fast",
      "slow",
      "fast",
      "steady",
      "fast",
    ]);
  });

  it("selects the focused option with Space", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Paces onChange={onChange} />);

    option("Fast").focus();
    await user.keyboard(" ");

    expect(onChange).toHaveBeenCalledExactlyOnceWith("fast");
    expect(checked()).toEqual(["fast"]);
  });

  it("keeps a single option selected and focusable", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <OptionGroup
        label="Baseline opponent"
        options={[{ value: "runbook", title: "Blue runbook" }]}
        value="runbook"
        onChange={onChange}
      />,
    );

    await user.tab();
    expect(option("Blue runbook")).toHaveFocus();
    await user.click(option("Blue runbook"));

    expect(option("Blue runbook")).toBeChecked();
    expect(onChange).not.toHaveBeenCalled();
  });

  describe("with an option that is unavailable", () => {
    const withUnavailable: OptionItem<Pace>[] = paces.map((pace) =>
      pace.value === "slow"
        ? { ...pace, unavailable: "Not on this track" }
        : pace,
    );

    function PacesWithUnavailable({
      onChange,
    }: {
      onChange: (value: Pace) => void;
    }) {
      const [value, setValue] = useState<Pace>("steady");
      return (
        <OptionGroup
          label="Pace"
          options={withUnavailable}
          value={value}
          onChange={(next) => {
            setValue(next);
            onChange(next);
          }}
        />
      );
    }

    function renderWithUnavailable() {
      const onChange = vi.fn();
      render(<PacesWithUnavailable onChange={onChange} />);
      return onChange;
    }

    it("keeps it in place, disabled, its reason read after its description", () => {
      renderWithUnavailable();

      expect(
        screen
          .getAllByRole("radio")
          .map((radio) => radio.getAttribute("value")),
      ).toEqual(["slow", "steady", "fast"]);
      expect(option("Slow")).toBeDisabled();
      expect(option("Slow")).toHaveAccessibleDescription(
        "Careful Checks everything twice Not on this track Speed 1 of 3",
      );
      expect(option("Slow").closest("label")).toHaveClass(styles.unavailable);
      expect(option("Steady")).toBeEnabled();
      expect(option("Steady").closest("label")).not.toHaveClass(
        styles.unavailable,
      );
    });

    it("ignores a click on it", async () => {
      const onChange = renderWithUnavailable();

      await userEvent.click(screen.getByText("Not on this track"));

      expect(onChange).not.toHaveBeenCalled();
      expect(checked()).toEqual(["steady"]);
    });

    it("skips it with the arrow keys, in both directions", async () => {
      const user = userEvent.setup();
      const onChange = renderWithUnavailable();
      option("Steady").focus();

      await user.keyboard("{ArrowUp}");
      expect(option("Fast")).toHaveFocus();

      await user.keyboard("{ArrowDown}");
      expect(option("Steady")).toHaveFocus();

      expect(onChange.mock.calls.map(([value]) => value)).toEqual([
        "fast",
        "steady",
      ]);
    });
  });

  it("is neutral rows by default, and takes a side color and the card layout", () => {
    const { unmount } = render(<Paces />);
    expect(screen.getByRole("radiogroup")).toHaveClass(
      styles.rows,
      styles.neutral,
    );
    unmount();

    render(<Paces accent="blue" layout="cards" />);
    expect(screen.getByRole("radiogroup")).toHaveClass(
      styles.cards,
      styles.blue,
    );
  });
});
