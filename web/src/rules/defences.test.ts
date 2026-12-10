import { describe, expect, it } from "vitest";
import {
  ALL_DEFENCES,
  NO_DEFENCES,
  defencesOn,
  parriedBy,
  parries,
} from "./defences.ts";

describe("defences", () => {
  it("lists the defences that are on, in screen order", () => {
    expect(defencesOn(undefined)).toEqual([]);
    expect(defencesOn({ ...NO_DEFENCES, config_guard: true })).toEqual([
      "config_guard",
    ]);
    expect(defencesOn(ALL_DEFENCES)).toHaveLength(3);
  });

  it("parries what the referee says they parry, and nothing else", () => {
    expect(parries(ALL_DEFENCES, "cpu_stress", "tasks")).toBe(true);
    expect(parries(ALL_DEFENCES, "packet_loss", "notifier")).toBe(true);
    expect(parries(ALL_DEFENCES, "pod_kill", "gateway")).toBe(true);
    expect(parries(ALL_DEFENCES, "bad_config", "gateway")).toBe(true);
    expect(parries(ALL_DEFENCES, "network_latency", "gateway")).toBe(false);
    expect(parries(NO_DEFENCES, "pod_kill", "tasks")).toBe(false);
    expect(parries(undefined, "pod_kill", "tasks")).toBe(false);
  });

  it("names the defences against each fault", () => {
    expect(parriedBy("bad_config")).toEqual([
      "spare_copies",
      "notify_queue",
      "config_guard",
    ]);
    expect(parriedBy("cpu_stress")).toEqual(["spare_copies", "notify_queue"]);
  });
});
