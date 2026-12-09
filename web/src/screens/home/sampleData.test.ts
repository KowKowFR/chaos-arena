import { describe, expect, it } from "vitest";
import {
  SAMPLE_FINAL_TICK,
  SAMPLE_LOOP_TICKS,
  SAMPLE_TICK_MS,
  sampleLatencyMs,
  sampleMatchFrame,
  sampleVerdicts,
} from "./sampleData.ts";

/** The frame at `second` of the round (ten ticks per second). */
const at = (second: number) => sampleMatchFrame(second * 10);

describe("sample match", () => {
  it("lasts one minute, in 100 ms ticks", () => {
    expect(SAMPLE_TICK_MS).toBe(100);
    expect(SAMPLE_LOOP_TICKS).toBe(600);
    expect(SAMPLE_FINAL_TICK).toBe(599);
  });

  it("starts on the scores of the design, with Blue idling", () => {
    const start = sampleMatchFrame(0);

    expect(start).toMatchObject({
      namespace: "arena",
      round: "07",
      service: "gateway",
      redModel: "Sonnet 5.5",
      blueModel: "Opus 5.5",
      second: 0,
      clock: "00:00",
      blueScore: 538,
      redScore: 412,
      latencyMs: 120,
      degraded: false,
      latencySeriesMs: [120],
    });
    expect(start.terminal).toEqual({
      history: [],
      line: "surveille le p95 et les erreurs…",
      typed: "",
    });
  });

  it("tells the story of a round: calm, attack, plateau, recovery, calm", () => {
    expect(sampleLatencyMs(5)).toBe(128);
    expect(sampleLatencyMs(6)).toBe(120);
    expect(sampleLatencyMs(13)).toBe(568);
    expect(sampleLatencyMs(14)).toBe(670);
    expect(sampleLatencyMs(33)).toBe(650);
    expect(sampleLatencyMs(45)).toBe(167);
    expect(sampleLatencyMs(46)).toBe(123);

    expect(at(9).degraded).toBe(true);
    expect(at(41).degraded).toBe(true);
    expect(at(42).degraded).toBe(false);
  });

  it("extends the latency series by one value per second", () => {
    expect(at(0).latencySeriesMs).toHaveLength(1);
    expect(at(30).latencySeriesMs).toHaveLength(31);
    expect(at(30).latencySeriesMs.at(-1)).toBe(at(30).latencyMs);
    // Nothing changes inside a second but the typing.
    expect(sampleMatchFrame(305).latencySeriesMs).toEqual(
      at(30).latencySeriesMs,
    );
  });

  it("scores Blue on detection, diagnosis and recovery", () => {
    expect(at(7).blueScore).toBe(538);
    expect(at(8).blueScore).toBe(558);
    expect(at(31).blueScore).toBe(598);
    expect(at(46).blueScore).toBe(628);
  });

  it("scores Red while its attack hurts, one point every four seconds", () => {
    expect(at(9).redScore).toBe(412);
    expect(at(10).redScore).toBe(413);
    expect(at(34).redScore).toBe(419);
    expect(at(59).redScore).toBe(419);
  });

  it("types Blue's terminal two characters per tick", () => {
    expect(sampleMatchFrame(3).terminal.typed).toBe("survei");
    expect(sampleMatchFrame(80).terminal).toEqual({
      history: [],
      line: "promql p95 by service → tasks 640 ms",
      typed: "",
    });
    expect(sampleMatchFrame(83).terminal.typed).toBe("promql");
    expect(at(15).terminal.typed).toBe("promql p95 by service → tasks 640 ms");
  });

  it("keeps the last three finished lines above the current one", () => {
    expect(at(16).terminal.history).toEqual([
      "promql p95 by service → tasks 640 ms",
    ]);
    expect(at(46).terminal).toEqual({
      history: [
        "pods(arena) → 5/5 Running",
        "logs tasks | grep notifier → timeouts",
        "declare(tasks, network_latency) → correct",
      ],
      line: "SLO au vert · manche gagnée",
      typed: "",
    });
  });

  it("ends on a finished round: full chart, final scores, last line written", () => {
    const end = sampleMatchFrame(SAMPLE_FINAL_TICK);

    expect(end).toMatchObject({
      second: 59,
      clock: "00:59",
      blueScore: 628,
      redScore: 419,
      latencyMs: 128,
      degraded: false,
    });
    expect(end.latencySeriesMs).toHaveLength(60);
    expect(end.terminal.typed).toBe("SLO au vert · manche gagnée");
  });

  it("loops, and tolerates ticks outside the round", () => {
    expect(sampleMatchFrame(SAMPLE_LOOP_TICKS)).toEqual(sampleMatchFrame(0));
    expect(sampleMatchFrame(SAMPLE_LOOP_TICKS + 83)).toEqual(
      sampleMatchFrame(83),
    );
    expect(sampleMatchFrame(-5)).toEqual(sampleMatchFrame(0));
  });
});

describe("sample verdicts", () => {
  it("show two allowed calls, then two refused ones with the reason", () => {
    expect(sampleVerdicts).toEqual([
      {
        allowed: true,
        call: "promql(p95 by service)",
        reason: "lecture seule",
      },
      {
        allowed: true,
        call: "restart(deployment=tasks)",
        reason: "1 action sur 4",
      },
      {
        allowed: false,
        call: 'exec(pod=tasks, cmd="rm -rf /")',
        reason: "outil interdit",
      },
      {
        allowed: false,
        call: "scale(notifier, replicas=40)",
        reason: "hors limites (1 à 5)",
      },
    ]);
  });
});
