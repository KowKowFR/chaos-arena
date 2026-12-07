import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { BrandPage } from "./BrandPage.tsx";

describe("BrandPage", () => {
  it("shows the color tokens and the typography under its title", () => {
    render(<BrandPage />);

    expect(
      screen.getByRole("heading", { level: 1, name: "Brand" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Colors" })).toHaveTextContent(
      "--bg",
    );
    expect(
      screen.getByRole("region", { name: "Typography" }),
    ).toHaveTextContent("Geist Mono");
  });
});
