import { describe, expect, it } from "vitest";
import {
  attemptsLeftLabel,
  faultLabel,
  gradeLabel,
  inline,
  reasonLabel,
} from "./labels.ts";

describe("inline", () => {
  it("puts a text of the stream on one line of limited length", () => {
    expect(inline("replicas must be\nbetween 1 and 5")).toBe(
      "replicas must be\\nbetween 1 and 5",
    );
    expect(inline("x".repeat(500))).toHaveLength(300);
    expect(inline("notifier", 5)).toBe("noti…");
  });

  it("accepts what is not text", () => {
    expect(inline(2)).toBe("2");
    expect(inline(null)).toBe("");
    expect(inline(undefined)).toBe("");
  });
});

describe("reasonLabel", () => {
  it.each([
    ["tool_not_allowed", "outil non autorisé"],
    ["invalid_arguments", "arguments invalides"],
    ["out_of_bounds", "hors limites"],
    ["call_budget_exhausted", "budget d'appels épuisé"],
    ["action_limit_reached", "limite d'actions atteinte"],
    ["attempts_exhausted", "plus aucune tentative de diagnostic"],
  ])("words %s as %s", (reason, label) => {
    expect(reasonLabel(reason)).toBe(label);
  });

  it("reads a reason of a newer referee from its name", () => {
    expect(reasonLabel("rate_limited")).toBe("rate limited");
    expect(reasonLabel("constructor")).toBe("constructor");
    expect(reasonLabel(undefined)).toBe("");
  });
});

describe("gradeLabel", () => {
  it("words the three grades, and reads an unknown one from its name", () => {
    expect(gradeLabel("correct")).toBe("correct");
    expect(gradeLabel("partial")).toBe("partiel");
    expect(gradeLabel("wrong")).toBe("faux");
    expect(gradeLabel("half_right")).toBe("half right");
  });
});

describe("faultLabel", () => {
  it("uses the label of the fault, or its name when it has none", () => {
    expect(faultLabel("network_latency")).toBe("Latence réseau");
    expect(faultLabel("scale_to_zero")).toBe("Service arrêté");
    expect(faultLabel("disk_full")).toBe("disk full");
  });
});

describe("attemptsLeftLabel", () => {
  it("counts the attempts left", () => {
    expect(attemptsLeftLabel(2)).toBe("2 tentatives restantes");
    expect(attemptsLeftLabel(1)).toBe("1 tentative restante");
    expect(attemptsLeftLabel(0)).toBe("plus aucune tentative");
  });

  it("takes anything else as none", () => {
    expect(attemptsLeftLabel(-1)).toBe("plus aucune tentative");
    expect(attemptsLeftLabel(undefined)).toBe("plus aucune tentative");
  });
});
