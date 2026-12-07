import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Badge, type BadgeTone } from "./Badge.tsx";
import styles from "./Badge.module.css";

describe("Badge", () => {
  it("is neutral by default", () => {
    render(<Badge>Balanced</Badge>);

    expect(screen.getByText("Balanced")).toHaveClass(
      styles.badge,
      styles.neutral,
    );
  });

  it.each<BadgeTone>(["neutral", "red", "blue", "green", "amber"])(
    "takes the %s tone",
    (tone) => {
      render(<Badge tone={tone}>Label</Badge>);

      expect(styles[tone]).toBeTruthy();
      expect(screen.getByText("Label")).toHaveClass(styles.badge, styles[tone]);
    },
  );
});
