import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SideChip } from "./SideChip.tsx";
import styles from "./SideChip.module.css";

describe("SideChip", () => {
  it.each(["red", "blue"] as const)(
    "shows the %s color and stays out of the accessibility tree",
    (side) => {
      const { container } = render(<SideChip side={side} />);

      const chip = container.firstElementChild;
      expect(chip).toHaveClass(styles.chip, styles[side]);
      expect(chip).toHaveAttribute("aria-hidden", "true");
    },
  );
});
