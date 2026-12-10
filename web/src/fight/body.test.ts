import { describe, expect, it } from "vitest";
import { ORGAN_OF_FAULT, bodyState } from "./body.ts";

const calm = {
  slo: {
    gateway_error_rate: 0,
    gateway_latency_p95_ms: 100,
    service_latency_p95_ms: {},
  },
  lastCall: null,
  lastDiagnosis: null,
  revealed: null,
};

describe("the body of the application", () => {
  it("names no organ while the attack is secret, only the symptoms", () => {
    const state = bodyState({
      ...calm,
      slo: {
        gateway_error_rate: 0.2,
        gateway_latency_p95_ms: 3000,
        service_latency_p95_ms: {},
      },
    });
    expect(state.hit).toEqual([]);
    expect(state.unwell).toBe(true);
    expect(state.symptoms).toHaveLength(2);
  });

  it("lights the organ of each revealed fault: the CPU is the brain", () => {
    expect(ORGAN_OF_FAULT.cpu_stress).toBe("brain");
    const state = bodyState({
      ...calm,
      revealed: {
        kind: "cpu_stress",
        target: "tasks",
        intensity: 80,
        justification: "",
        second: { kind: "network_latency", target: "gateway", intensity: 300 },
      },
    });
    expect(state.hit).toEqual(["brain", "nerves"]);
  });

  it("opens the memory drawers when Blue reads the logs", () => {
    const state = bodyState({
      ...calm,
      lastCall: { tool: "logs", service: "tasks", refused: false },
    });
    expect(state.drawersOpen).toBe(true);
    expect(state.care).toMatch(/souvenirs/);
    expect(bodyState(calm).care).toBeNull();
  });
});
