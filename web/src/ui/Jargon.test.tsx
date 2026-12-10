import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { explain } from "./jargon.ts";
import { Jargon } from "./Jargon.tsx";

describe("Jargon", () => {
  it("explains the jargon words of a sentence, once each", () => {
    const { container } = render(
      <p>
        <Jargon text="Le pod de la gateway redémarre, puis un autre pod." />
      </p>,
    );
    expect(container.textContent).toBe(
      "Le pod de la gateway redémarre, puis un autre pod.",
    );
    expect(container.querySelectorAll("[data-tip]")).toHaveLength(2);
    expect(screen.getByLabelText(/^pod \(Pod : une copie/)).toHaveAttribute(
      "tabindex",
      "0",
    );
  });

  it("knows a word in any case and form, and nothing else", () => {
    expect(explain("Pods")).toMatch(/^Pod :/);
    expect(explain("P95")).toMatch(/^p95 :/);
    expect(explain("podcast")).toBeNull();
  });
});
