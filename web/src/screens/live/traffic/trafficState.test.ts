import { describe, expect, it } from "vitest";
import { clock } from "../../../live/fixtures.ts";
import {
  ingest,
  selectAttackedAt,
  selectPhases,
  selectSlo,
  type PhaseEntry,
  type SloPoint,
} from "../../../live/index.ts";
import { createLiveStore } from "../../../live/store.ts";
import type { Phase } from "../../../types/index.ts";
import { sampleRound, sampleRoundId } from "../demo/sampleRound.ts";
import {
  MIN_CALM_SAMPLES,
  calmEnd,
  trafficState,
  type TrafficState,
} from "./trafficState.ts";

/** Values of one sample; `null` is a series without a value. */
type Values = {
  gateway?: number | null;
  tasks?: number | null;
  notifier?: number | null;
  errors?: number | null;
};

/** The calm of the fixtures: what each series reads before the attack. */
const CALM = { gateway: 120, tasks: 98, notifier: 31, errors: 0.002 };

/** A sample taken `second` seconds into the round. */
function point(second: number, values: Values = {}): SloPoint {
  const { gateway, tasks, notifier, errors } = { ...CALM, ...values };
  const at = clock(second);
  return {
    seq: second + 1,
    at,
    t: Date.parse(at),
    sample: {
      gateway_error_rate: errors,
      gateway_latency_p95_ms: gateway,
      service_latency_p95_ms: {
        ...(gateway !== null && { gateway }),
        ...(tasks !== null && { tasks }),
        ...(notifier !== null && { notifier }),
      },
    },
  };
}

/** The attack of the fixtures is applied 6 s into the round. */
const ATTACK = Date.parse(clock(6));

/** Three calm samples, then one sample every 2 s with `after`. */
function series(...after: Values[]): SloPoint[] {
  return [
    point(0),
    point(2),
    point(4),
    ...after.map((values, index) => point(6 + index * 2, values)),
  ];
}

/** The state after a calm and the samples that follow the attack. */
function after(...values: Values[]): TrafficState {
  return trafficState(series(...values), ATTACK);
}

function entry(phase: Phase, second: number): PhaseEntry {
  return { phase, at: clock(second) };
}

describe("calmEnd", () => {
  it("is when Red's attack was applied", () => {
    const phases = [entry("open", 0), entry("attack", 3)];

    expect(calmEnd(clock(8), phases)).toBe(Date.parse(clock(8)));
  });

  it("has no end while the round is calm or Red is choosing", () => {
    expect(calmEnd(null, [entry("open", 0)])).toBe(Infinity);
    expect(calmEnd(null, [entry("open", 0), entry("attack", 3)])).toBe(
      Infinity,
    );
  });

  it("falls back on the phase that follows the attack when its event was missed", () => {
    const phases = [
      entry("open", 0),
      entry("attack", 3),
      entry("in_progress", 8),
      entry("recovering", 40),
    ];

    expect(calmEnd(null, phases)).toBe(Date.parse(clock(8)));
  });

  it("knows no calm when the start of the round was missed", () => {
    expect(calmEnd(null, [])).toBe(0);
    expect(calmEnd(null, [entry("in_progress", 8)])).toBe(0);
    expect(
      calmEnd(null, [entry("recovering", 40), entry("finished", 60)]),
    ).toBe(0);
  });
});

describe("trafficState, without a reference", () => {
  it("knows nothing of a round without a sample", () => {
    const state = trafficState([], Infinity);
    const unknown = {
      status: "unknown",
      value: null,
      baseline: null,
      delta: null,
    };

    expect(state.sampled).toBe(false);
    expect(state.services).toEqual({
      gateway: unknown,
      tasks: unknown,
      notifier: unknown,
    });
    expect(state.edges).toEqual({
      "gateway-tasks": unknown,
      "tasks-notifier": unknown,
    });
    expect(state.errors).toEqual(unknown);
  });

  it("shows values without rating them until the calm gave enough samples", () => {
    const state = trafficState(
      [point(0), point(2)].slice(0, MIN_CALM_SAMPLES - 1),
      Infinity,
    );

    expect(state.sampled).toBe(true);
    expect(state.services.tasks).toEqual({
      status: "unrated",
      value: 98,
      baseline: null,
      delta: null,
    });
    expect(state.errors.status).toBe("unrated");
  });

  it("rates nothing when no sample is known to be calm, however slow", () => {
    const points = [
      point(20, { tasks: 640 }),
      point(22, { tasks: 640 }),
      point(24, { tasks: 640, errors: 0.5 }),
    ];

    const state = trafficState(points, 0);

    expect(state.services.tasks.status).toBe("unrated");
    expect(state.services.tasks.value).toBe(640);
    expect(state.edges["gateway-tasks"].status).toBe("unrated");
    expect(state.errors.status).toBe("unrated");
  });

  it("does not take samples of the attack for the calm", () => {
    // Two calm samples only: the slow ones that follow are no baseline.
    const points = [
      point(0),
      point(2),
      point(6, { tasks: 640 }),
      point(8, { tasks: 640 }),
    ];

    expect(trafficState(points, ATTACK).services.tasks.status).toBe("unrated");
  });
});

describe("trafficState, in the calm", () => {
  it("rates every service normal against the median of the calm", () => {
    const state = trafficState([point(0), point(2), point(4)], Infinity);

    expect(state.services).toEqual({
      gateway: { status: "ok", value: 120, baseline: 120, delta: 0 },
      tasks: { status: "ok", value: 98, baseline: 98, delta: 0 },
      notifier: { status: "ok", value: 31, baseline: 31, delta: 0 },
    });
    expect(state.errors).toEqual({
      status: "ok",
      value: 0.002,
      baseline: 0.002,
      delta: 0,
    });
  });

  it("takes the median, so one odd sample does not move the baseline", () => {
    const points = [
      point(0, { tasks: 96 }),
      point(2, { tasks: 900 }),
      point(4, { tasks: 98 }),
      point(6, { tasks: 100 }),
    ];

    const state = trafficState(points, Infinity);

    // Median of 96, 98, 100 and 900.
    expect(state.services.tasks.baseline).toBe(99);
    expect(state.services.tasks.status).toBe("ok");
  });

  it("keeps the baseline of the calm once the attack is applied", () => {
    const state = after({ tasks: 640 }, { tasks: 640 }, { tasks: 640 });

    expect(state.services.tasks.baseline).toBe(98);
    expect(state.services.gateway.baseline).toBe(120);
  });
});

describe("trafficState, a slow service", () => {
  it("is slow from its baseline plus 100 ms when that is more than half of it", () => {
    // Baseline 98 ms: slow from 198 ms.
    expect(after({ tasks: 197 }).services.tasks.status).toBe("ok");
    expect(after({ tasks: 198 }).services.tasks).toEqual({
      status: "slow",
      value: 198,
      baseline: 98,
      delta: 100,
    });
  });

  it("is slow from one and a half times its baseline when that is more than 100 ms", () => {
    const slowCalm = [
      point(0, { tasks: 400 }),
      point(2, { tasks: 400 }),
      point(4, { tasks: 400 }),
    ];
    const at = (tasks: number) =>
      trafficState([...slowCalm, point(6, { tasks })], ATTACK).services.tasks
        .status;

    expect(at(599)).toBe("ok");
    expect(at(600)).toBe("slow");
  });

  it("marks the call that leads to it, with the rise of its own p95", () => {
    const state = after({ gateway: 660, tasks: 640 });

    expect(state.edges["gateway-tasks"]).toEqual({
      status: "slow",
      value: 640,
      baseline: 98,
      delta: 542,
    });
    // notifier answers as before: its call is not blamed for tasks.
    expect(state.services.notifier.status).toBe("ok");
    expect(state.edges["tasks-notifier"].status).toBe("ok");
  });

  it("marks the call to notifier when notifier itself is slow", () => {
    const state = after({ notifier: 400 });

    expect(state.edges["tasks-notifier"]).toMatchObject({
      status: "slow",
      delta: 369,
    });
    expect(state.edges["gateway-tasks"].status).toBe("ok");
  });

  it("marks no call for a slow gateway: no call of the map leads to it", () => {
    const state = after({ gateway: 660 });

    expect(state.services.gateway).toMatchObject({
      status: "slow",
      delta: 540,
    });
    expect(state.edges["gateway-tasks"].status).toBe("ok");
    expect(state.edges["tasks-notifier"].status).toBe("ok");
  });

  it("reads the p95 of the gateway from its own field when the map lacks it", () => {
    const sample = point(6, { gateway: 660 });
    delete sample.sample.service_latency_p95_ms.gateway;

    const state = trafficState([...series(), sample], ATTACK);

    expect(state.services.gateway).toMatchObject({
      status: "slow",
      value: 660,
    });
  });
});

describe("trafficState, hysteresis and recovery", () => {
  // Baseline 98 ms: slow from 198 ms, normal again under 148 ms.

  it("stays normal while the p95 hovers under the entry limit", () => {
    const state = after({ tasks: 170 }, { tasks: 190 }, { tasks: 150 });

    expect(state.services.tasks.status).toBe("ok");
  });

  it("stays slow while the p95 hovers between the two limits", () => {
    const state = after({ tasks: 640 }, { tasks: 190 }, { tasks: 148 });

    expect(state.services.tasks.status).toBe("slow");
    expect(state.services.tasks.delta).toBe(50);
  });

  it("does not blink when the p95 crosses the entry limit back and forth", () => {
    const statuses = [200, 196, 201, 195, 199].map(
      (_, index, values) =>
        after(...values.slice(0, index + 1).map((tasks) => ({ tasks })))
          .services.tasks.status,
    );

    expect(statuses).toEqual(["slow", "slow", "slow", "slow", "slow"]);
  });

  it("is normal again once the p95 is back under the exit limit", () => {
    const state = after({ tasks: 640 }, { tasks: 300 }, { tasks: 147 });

    expect(state.services.tasks).toEqual({
      status: "ok",
      value: 147,
      baseline: 98,
      delta: 49,
    });
    expect(state.edges["gateway-tasks"].status).toBe("ok");
  });

  it("can be slow again after a recovery", () => {
    const state = after({ tasks: 640 }, { tasks: 100 }, { tasks: 500 });

    expect(state.services.tasks.status).toBe("slow");
  });

  it("does not blink either when the p95 crosses the exit limit back and forth", () => {
    const values = [640, 147, 149, 146, 150];
    const statuses = values.map(
      (_, index) =>
        after(...values.slice(0, index + 1).map((tasks) => ({ tasks })))
          .services.tasks.status,
    );

    expect(statuses).toEqual(["slow", "ok", "ok", "ok", "ok"]);
  });
});

describe("trafficState, missing values", () => {
  it("calls silent a service the latest sample has no value for", () => {
    const state = after({ notifier: null });

    expect(state.services.notifier).toEqual({
      status: "silent",
      value: null,
      baseline: 31,
      delta: null,
    });
    expect(state.edges["tasks-notifier"].status).toBe("silent");
    expect(state.services.tasks.status).toBe("ok");
  });

  it("does not take silence for zero, nor for a recovery", () => {
    const state = after({ tasks: 640 }, { tasks: null }, { tasks: 170 });

    // 170 ms is between the limits: still slow, as before the silence.
    expect(state.services.tasks.status).toBe("slow");
  });

  it("leaves silent samples out of the baseline", () => {
    const points = [
      point(0, { notifier: null }),
      point(2),
      point(4),
      point(6, { notifier: 400 }),
    ];

    // Two calm values only for notifier, three for the others.
    const state = trafficState(points, ATTACK);

    expect(state.services.notifier.status).toBe("unrated");
    expect(state.services.tasks.status).toBe("ok");
  });

  it("calls every service silent when a sample has no value at all", () => {
    const state = after({
      gateway: null,
      tasks: null,
      notifier: null,
      errors: null,
    });

    expect(state.sampled).toBe(true);
    expect(
      Object.values(state.services).map((reading) => reading.status),
    ).toEqual(["silent", "silent", "silent"]);
    expect(state.errors).toMatchObject({ status: "silent", value: null });
  });

  it("is silent from the first sample when nothing was ever reported", () => {
    const state = trafficState(
      [point(0, { gateway: null, tasks: null, notifier: null, errors: null })],
      Infinity,
    );

    expect(state.services.tasks).toEqual({
      status: "silent",
      value: null,
      baseline: null,
      delta: null,
    });
  });

  it("treats a value that is not a number as missing", () => {
    const state = after({ tasks: Number.NaN, errors: Number.NaN });

    expect(state.services.tasks.status).toBe("silent");
    expect(state.errors.status).toBe("silent");
  });
});

describe("trafficState, the error rate of the gateway", () => {
  // Baseline 0.2 %: high from 2.2 %, normal again under 1.2 %.

  it("is high from two points above its calm median", () => {
    expect(after({ errors: 0.021 }).errors.status).toBe("ok");
    expect(after({ errors: 0.022 }).errors).toMatchObject({
      status: "high",
      value: 0.022,
      baseline: 0.002,
    });
  });

  it("stays high between the two limits and leaves under one point", () => {
    expect(after({ errors: 0.3 }, { errors: 0.015 }).errors.status).toBe(
      "high",
    );
    expect(after({ errors: 0.3 }, { errors: 0.011 }).errors.status).toBe("ok");
  });

  it("says nothing of the latency: a service down answers fast errors", () => {
    const state = after({ gateway: 4, tasks: null, errors: 1 });

    expect(state.errors.status).toBe("high");
    expect(state.services.gateway.status).toBe("ok");
    expect(state.services.tasks.status).toBe("silent");
  });
});

describe("trafficState, on the sample round of /live?demo=1", () => {
  it("follows the round: calm, tasks and the gateway slow, then back to normal", () => {
    const start = Date.parse(clock(0));
    const id = sampleRoundId(7);
    const store = createLiveStore();
    /** "second: gateway tasks notifier", each time a status changes. */
    const changes: string[] = [];

    sampleRound(7, start, { red: 412, blue: 538 }).events.forEach(
      ({ atMs, roundId, payload }, index) => {
        ingest(store, [
          {
            seq: index + 1,
            at: new Date(atMs).toISOString(),
            round_id: roundId,
            ...payload,
          },
        ]);
        if (payload.type !== "slo.sample") {
          return;
        }
        const live = store.getState();
        const { services } = trafficState(
          selectSlo(id)(live),
          calmEnd(selectAttackedAt(id)(live), selectPhases(id)(live)),
        );
        const statuses = [services.gateway, services.tasks, services.notifier]
          .map((reading) => reading.status)
          .join(" ");
        if (changes.at(-1)?.split(": ")[1] !== statuses) {
          changes.push(`${(atMs - start) / 1000}: ${statuses}`);
        }
      },
    );

    // The attack is applied at 8 s and lifted from 65 s. notifier never
    // moves, so the call that leads to it is never marked.
    expect(changes).toEqual([
      "0: unrated unrated unrated",
      "4: ok ok ok",
      "10: slow ok ok",
      "12: slow slow ok",
      "76: slow ok ok",
      "78: ok ok ok",
    ]);
  });
});
