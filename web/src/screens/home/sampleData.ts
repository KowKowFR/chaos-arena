import { messages } from "../../i18n/index.ts";

// SAMPLE DATA of the Home page, all of it, in one place.
//
// Nothing here comes from the referee. The Home page shows a scripted
// one-minute round that loops, and example referee verdicts. Every block
// that shows the round carries the amber "Sample data" badge
// (design/DESIGN.md §1, "Honest data").
//
// To wire real data: make `useSampleMatch` (useSampleMatch.ts) return a
// `MatchFrame` built from the live event store, then remove the badges.
// The blocks only know the `MatchFrame` shape.

const t = messages.home;

/** One step of the sample round: 100 ms. */
export const SAMPLE_TICK_MS = 100;
const TICKS_PER_SECOND = 10;
const LOOP_SECONDS = 60;
/** The sample round starts over after this many ticks (one minute). */
export const SAMPLE_LOOP_TICKS = LOOP_SECONDS * TICKS_PER_SECOND;
/** Last tick of the loop: the finished round, shown when motion is reduced. */
export const SAMPLE_FINAL_TICK = SAMPLE_LOOP_TICKS - 1;
/** Characters Blue's terminal types per tick. */
const TYPED_CHARS_PER_TICK = 2;
/** Finished lines kept above the line being typed. */
const TERMINAL_HISTORY = 3;
/** Above this p95 the latency reads as degraded. */
const DEGRADED_ABOVE_MS = 300;

/** The fixed part of the sample match. */
const sampleMatch = {
  namespace: "arena",
  round: "07",
  service: "gateway",
  redModel: "Sonnet 5.5",
  blueModel: "Opus 5.5",
} as const;

/** What Blue's terminal writes, and the second at which each line starts. */
const terminalScript: readonly { startsAt: number; line: string }[] = [
  { startsAt: 0, line: t.preview.watching },
  { startsAt: 8, line: "promql p95 by service → tasks 640 ms" },
  { startsAt: 16, line: "pods(arena) → 5/5 Running" },
  { startsAt: 24, line: "logs tasks | grep notifier → timeouts" },
  { startsAt: 31, line: "declare(tasks, network_latency) → correct" },
  { startsAt: 46, line: t.preview.roundWon },
];

/**
 * p95 latency of the gateway, in ms, at `second` of the sample round: calm,
 * a ramp when Red attacks (6 s), a plateau, the recovery after Blue's
 * diagnosis (34 s), calm again (46 s).
 */
export function sampleLatencyMs(second: number): number {
  if (second < 6) return 120 + (second % 3) * 4;
  if (second < 14) return 120 + (second - 6) * 64;
  if (second < 34) return 640 + ((second * 7) % 5) * 10;
  if (second < 46) return 640 - (second - 34) * 43;
  return 118 + (second % 3) * 5;
}

/** One instant of a match, as the Home page shows it. */
export interface MatchFrame {
  /** Kubernetes namespace of the arena. */
  namespace: string;
  /** Number of the round being played, as displayed ("07"). */
  round: string;
  /** Service whose p95 latency is charted. */
  service: string;
  redModel: string;
  blueModel: string;
  /** Seconds since the round started. */
  second: number;
  /** Round clock, `mm:ss`. */
  clock: string;
  redScore: number;
  blueScore: number;
  /** p95 of the gateway, one value per second since the round started. */
  latencySeriesMs: readonly number[];
  /** Latest p95 of the gateway. */
  latencyMs: number;
  /** Whether that p95 is above the healthy range. */
  degraded: boolean;
  terminal: {
    /** Lines already written, oldest first. */
    history: readonly string[];
    /** The line being written, in full. */
    line: string;
    /** The part of that line written so far. */
    typed: string;
  };
}

/** The sample round at `tick` (100 ms each). Loops every minute. */
export function sampleMatchFrame(tick: number): MatchFrame {
  const loopTick = Math.max(0, Math.floor(tick)) % SAMPLE_LOOP_TICKS;
  const second = Math.floor(loopTick / TICKS_PER_SECOND);

  const currentIndex = terminalScript.findLastIndex(
    (entry) => entry.startsAt <= second,
  );
  const current = terminalScript[Math.max(0, currentIndex)];
  const typedChars =
    (loopTick - current.startsAt * TICKS_PER_SECOND) * TYPED_CHARS_PER_TICK;
  // The first line is Blue idling: it never stays in the history.
  const history = terminalScript
    .slice(1, Math.max(1, currentIndex))
    .slice(-TERMINAL_HISTORY)
    .map((entry) => entry.line);

  const latencySeriesMs = Array.from({ length: second + 1 }, (_, index) =>
    sampleLatencyMs(index),
  );
  const latencyMs = sampleLatencyMs(second);

  return {
    ...sampleMatch,
    second,
    clock: `00:${String(second).padStart(2, "0")}`,
    // Red scores while its attack hurts; Blue scores when it detects (8 s),
    // diagnoses (31 s) and when the SLO is green again (46 s).
    redScore: 412 + Math.floor(Math.min(Math.max(second - 6, 0), 28) / 4),
    blueScore:
      538 +
      (second >= 8 ? 20 : 0) +
      (second >= 31 ? 40 : 0) +
      (second >= 46 ? 30 : 0),
    latencySeriesMs,
    latencyMs,
    degraded: latencyMs > DEGRADED_ABOVE_MS,
    terminal: {
      history,
      line: current.line,
      typed: current.line.slice(0, Math.max(0, typedChars)),
    },
  };
}

/** A tool call an agent asked for, and what the referee answered. */
export interface SampleVerdict {
  allowed: boolean;
  call: string;
  reason: string;
}

/** Example verdicts of the referee, for the Security block. */
export const sampleVerdicts: readonly SampleVerdict[] = [
  {
    allowed: true,
    call: "promql(p95 by service)",
    reason: t.security.readOnly,
  },
  {
    allowed: true,
    call: "restart(deployment=tasks)",
    reason: t.security.actionBudget,
  },
  {
    allowed: false,
    call: 'exec(pod=tasks, cmd="rm -rf /")',
    reason: t.security.forbiddenTool,
  },
  {
    allowed: false,
    call: "scale(notifier, replicas=40)",
    reason: t.security.outOfBounds,
  },
];
