import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { BodyView } from "./BodyView.tsx";

describe("BodyView", () => {
  it("shows the hit organ once revealed, Blue's care and the legend", () => {
    render(
      <BodyView
        input={{
          slo: null,
          lastDiagnosis: null,
          lastCall: { tool: "restart", service: "tasks", refused: false },
          revealed: {
            kind: "cpu_stress",
            target: "tasks",
            intensity: 80,
            justification: "",
          },
        }}
      />,
    );

    expect(screen.getByText("Organe touché : Cerveau")).toBeInTheDocument();
    expect(screen.getByText(/fait dormir l'organe/)).toBeInTheDocument();
    expect(
      screen.getByRole("table", { name: "Le corps ↔ l'informatique" }),
    ).toBeInTheDocument();
  });
});
