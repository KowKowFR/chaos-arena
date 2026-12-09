import { describe, expect, it } from "vitest";
import { faultsOf, isCombined, type Attack } from "./index.ts";

describe("faultsOf", () => {
  const single: Attack = {
    kind: "packet_loss",
    target: "notifier",
    intensity: 40,
    justification: "Start far from the gateway.",
  };

  it("reads an attack of one fault, as stored before combinations", () => {
    expect(faultsOf(single)).toEqual([
      { kind: "packet_loss", target: "notifier", intensity: 40 },
    ]);
    expect(isCombined(single)).toBe(false);
  });

  it("puts the first fault first and the second one after it", () => {
    const combined: Attack = {
      ...single,
      second: { kind: "http_error", target: "tasks", intensity: null },
    };

    expect(faultsOf(combined)).toEqual([
      { kind: "packet_loss", target: "notifier", intensity: 40 },
      { kind: "http_error", target: "tasks", intensity: null },
    ]);
    expect(isCombined(combined)).toBe(true);
  });
});
