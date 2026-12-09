import { describe, expect, it } from "vitest";
import {
  MAX_VALUE_CHARS,
  actorLabel,
  faultLabel,
  formatClock,
  gradeLabel,
  outcomeLabel,
  plain,
  reasonLabel,
} from "./labels.ts";

describe("plain", () => {
  it("prints a value of the log as one line of text", () => {
    expect(plain("tasks")).toBe("tasks");
    expect(plain(30)).toBe("30");
    expect(plain(null)).toBe("");
    expect(plain(undefined)).toBe("");
  });

  it("escapes line breaks and invisible characters", () => {
    expect(plain("a\nb")).toBe("a\\nb");
    expect(plain("‮evil")).toBe("\\u{202e}evil");
  });

  it("clips a long value", () => {
    const long = "x".repeat(MAX_VALUE_CHARS + 10);

    expect(plain(long)).toHaveLength(MAX_VALUE_CHARS);
    expect(plain(long).endsWith("…")).toBe(true);
    expect(plain(long, 5)).toBe("xxxx…");
  });
});

describe("labels", () => {
  it("names the eight faults as the contract does", () => {
    expect(
      [
        "pod_kill",
        "network_latency",
        "packet_loss",
        "http_error",
        "cpu_stress",
        "memory_stress",
        "bad_config",
        "scale_to_zero",
      ].map(faultLabel),
    ).toEqual([
      "Pod tué",
      "Latence réseau",
      "Perte de paquets",
      "Réponses en erreur",
      "CPU saturé",
      "Mémoire saturée",
      "Mauvaise configuration",
      "Service arrêté",
    ]);
  });

  it("names the six outcomes", () => {
    expect(
      [
        "recovered",
        "open_timed_out",
        "attack_timed_out",
        "in_progress_timed_out",
        "recovering_timed_out",
        "stopped",
      ].map(outcomeLabel),
    ).toEqual([
      "Retour au vert",
      "Cible jamais calme",
      "Pas d'attaque à temps",
      "Pas de diagnostic correct à temps",
      "SLO restés au rouge",
      "Arrêtée",
    ]);
  });

  it("names refusals, grades and actors", () => {
    expect(reasonLabel("out_of_bounds")).toBe("hors limites");
    expect(reasonLabel("attempts_exhausted")).toBe(
      "plus aucune tentative de diagnostic",
    );
    expect(gradeLabel("partial")).toBe("partiel");
    expect(actorLabel("referee")).toBe("Arbitre");
  });

  it("shows a value it has no label for from its own name", () => {
    expect(faultLabel("disk_full")).toBe("disk full");
    expect(outcomeLabel("referee_stopped")).toBe("referee stopped");
    expect(reasonLabel(42)).toBe("42");
    expect(actorLabel("toString")).toBe("toString");
    expect(faultLabel("__proto__")).toBe("  proto  ");
  });
});

describe("formatClock", () => {
  it.each([
    [0, "00:00"],
    [999, "00:00"],
    [4_000, "00:04"],
    [152_000, "02:32"],
    [600_000, "10:00"],
    [6_000_000, "100:00"],
  ])("prints %d ms as %s", (ms, clock) => {
    expect(formatClock(ms)).toBe(clock);
  });

  it("never prints a negative or broken time", () => {
    expect(formatClock(-5_000)).toBe("00:00");
    expect(formatClock(Number.NaN)).toBe("00:00");
  });
});
