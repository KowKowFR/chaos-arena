import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { BrandPage } from "./BrandPage.tsx";

describe("BrandPage", () => {
  it("shows the color tokens and the typography under its title", () => {
    render(<BrandPage />);

    expect(
      screen.getByRole("heading", { level: 1, name: "Charte" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Couleurs" })).toHaveTextContent(
      "--bg",
    );
    expect(
      screen.getByRole("region", { name: "Typographie" }),
    ).toHaveTextContent("Geist Mono");
  });
});
