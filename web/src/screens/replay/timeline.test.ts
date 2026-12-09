import { describe, expect, it } from "vitest";
import { LOST, RUNNING, callStep } from "./fixtures.ts";
import { readSteps } from "./steps.ts";
import {
  firstSentence,
  formatDuration,
  readMarkers,
  timeOfDay,
  timelineRows,
  timelineSummary,
} from "./timeline.ts";
import { stepTitle } from "./title.ts";

function rowsOf(log = LOST) {
  const steps = readSteps(log.steps);
  return timelineRows(steps, steps.map(stepTitle), readMarkers(log.markers));
}

describe("readMarkers", () => {
  it("reads the phases and the changes of colour of the log", () => {
    expect(readMarkers(LOST.markers)).toHaveLength(4);
  });

  it("reads no marker from a log served before markers existed", () => {
    expect(readMarkers(undefined)).toEqual([]);
    expect(readMarkers("nope")).toEqual([]);
  });

  it("skips a marker of a kind or a phase it does not know", () => {
    const at = "2026-12-07T14:52:00Z";
    expect(
      readMarkers([
        { at, offset_ms: 1, type: "alert", name: "x" },
        { at, offset_ms: 1, type: "phase", phase: "lunch" },
        { at, offset_ms: -1, type: "phase", phase: "attack" },
        { at, offset_ms: 1, type: "slo", colour: "purple" },
        { at, offset_ms: 2, type: "slo", colour: "red" },
      ]),
    ).toEqual([
      {
        at,
        offset_ms: 2,
        type: "slo",
        colour: "red",
        gateway_error_rate_permille: null,
        gateway_latency_p95_ms: null,
      },
    ]);
  });
});

describe("timelineRows", () => {
  it("puts the steps and the markers in the order of the round clock", () => {
    const rows = rowsOf();
    expect(rows.map((row) => row.offsetMs)).toEqual(
      [...rows.map((row) => row.offsetMs)].sort((a, b) => a - b),
    );
    expect(rows).toHaveLength(LOST.steps.length + 4);
  });

  it("puts a marker before a step of the same instant", () => {
    const rows = rowsOf();
    const applied = rows.findIndex((row) =>
      row.what.startsWith("Panne appliquée"),
    );
    expect(rows[applied + 1]?.tone).toBe("red");
    expect(rows[applied + 1]?.stepIndex).toBe(0);
  });

  it("writes the time of day in Paris time and the SLO values", () => {
    const red = rowsOf().find((row) => row.what === "Les SLO passent au rouge");
    expect(red).toMatchObject({
      time: "15:53:30",
      tone: "red",
      detail: "erreurs 4,1 % · p95 660 ms",
      stepIndex: null,
    });
  });

  it("gives each line the time until the next one, none to the last", () => {
    const rows = rowsOf();
    rows.slice(0, -1).forEach((row, index) => {
      expect(row.untilNextMs).toBe(
        (rows[index + 1]?.offsetMs ?? 0) - row.offsetMs,
      );
    });
    expect(rows.at(-1)?.untilNextMs).toBeNull();
  });

  it("keeps the model time of a step, and none for an old log", () => {
    const rows = rowsOf();
    expect(rows.filter((row) => row.modelMs !== null)).toHaveLength(5);
    const old = readSteps([{ ...callStep(10, "pods"), model_ms: undefined }]);
    expect(timelineRows(old, ["Pods"], [])[0]?.modelMs).toBeNull();
  });

  it("shows only Blue's steps and the markers while the round is played", () => {
    expect(rowsOf(RUNNING).map((row) => row.tone)).toEqual([
      "red",
      "blue",
      "blue",
    ]);
  });
});

describe("timelineSummary", () => {
  it("measures the first action, the diagnosis and the recovery", () => {
    const steps = readSteps(LOST.steps);
    const summary = timelineSummary(steps, readMarkers(LOST.markers));
    expect(summary.firstActionMs).toBe(37_000);
    expect(summary.diagnosisMs).toBeNull();
    expect(summary.recoveryMs).toBeNull();
    expect(summary.modelMs).toEqual({ red: 6_200, blue: 21_100 });
  });

  it("knows nothing without markers", () => {
    const summary = timelineSummary(readSteps(LOST.steps), []);
    expect(summary.firstActionMs).toBeNull();
  });
});

describe("firstSentence", () => {
  it("keeps the first sentence of the reasoning, on one line", () => {
    expect(firstSentence("The p95 is high.\nWhich service? Let me see.")).toBe(
      "The p95 is high.",
    );
    expect(firstSentence("  no stop at all  ")).toBe("no stop at all");
    expect(firstSentence("")).toBe("");
    expect(firstSentence("v1.2 is out")).toBe("v1.2 is out");
    expect(firstSentence("x".repeat(300))).toHaveLength(140);
  });

  it("explains each step by what its agent wrote", () => {
    const attack = rowsOf().find((row) => row.stepIndex === 0);
    expect(attack?.detail).toBe("Blue often blames the wrong service.");
  });
});

describe("formats", () => {
  it("writes durations in ms, s or min", () => {
    expect(formatDuration(850)).toBe("850 ms");
    expect(formatDuration(4_200)).toBe("4,2 s");
    expect(formatDuration(37_000)).toBe("37 s");
    expect(formatDuration(125_000)).toBe("2 min 05 s");
    expect(formatDuration(-1)).toBe("");
  });

  it("writes the time of day in Paris time, or the text it was given", () => {
    expect(timeOfDay("2026-07-01T12:00:00Z")).toBe("14:00:00");
    expect(timeOfDay("not a date")).toBe("not a date");
  });
});
