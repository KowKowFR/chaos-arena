/**
 * The timeline of a round (the "Timeline" card of the Replay screen): every
 * step of the two sides and every marker of the referee (the phases the
 * round entered, the SLOs changing colour), in one list, in the order they
 * happened, each with its time of day, its time on the round clock and how
 * long it lasted until the next line.
 *
 * Markers come from `log.markers` (docs/read-api.md). A log served before
 * markers existed has none, and a marker of a kind this build does not know
 * is skipped, as the contract asks.
 */
import { locale, messages } from "../../i18n/index.ts";
import type { Phase } from "../../types/index.ts";
import { actorLabel, plain } from "./labels.ts";
import type { ReplayStep } from "./steps.ts";

const t = messages.replay.timeline;

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isCount(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0;
}

const PHASES: ReadonlySet<unknown> = new Set<Phase>([
  "open",
  "attack",
  "in_progress",
  "recovering",
  "finished",
]);

/** A marker the screen can show. */
export type ReplayMarker =
  | { at: string; offset_ms: number; type: "phase"; phase: Phase }
  | {
      at: string;
      offset_ms: number;
      type: "slo";
      colour: "green" | "red";
      gateway_error_rate_permille: number | null;
      gateway_latency_p95_ms: number | null;
    };

/** The markers of `markers` the screen can read, in their order. */
export function readMarkers(markers: unknown): ReplayMarker[] {
  if (!Array.isArray(markers)) {
    return [];
  }
  const readable: ReplayMarker[] = [];
  for (const marker of markers) {
    if (
      !isObject(marker) ||
      typeof marker.at !== "string" ||
      !isCount(marker.offset_ms)
    ) {
      continue;
    }
    if (marker.type === "phase" && PHASES.has(marker.phase)) {
      readable.push({
        at: marker.at,
        offset_ms: marker.offset_ms,
        type: "phase",
        phase: marker.phase as Phase,
      });
    } else if (
      marker.type === "slo" &&
      (marker.colour === "green" || marker.colour === "red")
    ) {
      readable.push({
        at: marker.at,
        offset_ms: marker.offset_ms,
        type: "slo",
        colour: marker.colour,
        gateway_error_rate_permille: isCount(marker.gateway_error_rate_permille)
          ? marker.gateway_error_rate_permille
          : null,
        gateway_latency_p95_ms: isCount(marker.gateway_latency_p95_ms)
          ? marker.gateway_latency_p95_ms
          : null,
      });
    }
  }
  return readable;
}

/** Longest explanation printed on a line of the timeline. */
export const MAX_EXPLANATION_CHARS = 140;

/**
 * The first sentence of what an agent wrote before a step, as one plain
 * line of at most {@link MAX_EXPLANATION_CHARS}; empty when it wrote
 * nothing.
 */
export function firstSentence(reasoning: string): string {
  const text = reasoning.trim();
  const end = text.search(/[.!?…](\s|$)/);
  return plain(
    end === -1 ? text : text.slice(0, end + 1),
    MAX_EXPLANATION_CHARS,
  );
}

/** The colour a line of the timeline takes. */
export type TimelineTone = "red" | "blue" | "referee" | "green";

/** One line of the timeline. */
export type TimelineRow = {
  key: string;
  /** Time of day, Paris time: "14:52:04". */
  time: string;
  /** Round clock, milliseconds since the round was opened. */
  offsetMs: number;
  tone: TimelineTone;
  /** "Red", "Blue", "Referee". */
  who: string;
  /** What happened. */
  what: string;
  /**
   * More about it: the SLO values of a marker, the first sentence of the
   * reasoning of a step; empty when there is nothing more.
   */
  detail: string;
  /** The position of the step in the player; `null` for a marker. */
  stepIndex: number | null;
  /** How long the model of the side worked on the way to this step. */
  modelMs: number | null;
  /** Until the next line; `null` for the last line. */
  untilNextMs: number | null;
};

const TIME = new Intl.DateTimeFormat(locale, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hourCycle: "h23",
  timeZone: "Europe/Paris",
});

/** "14:52:04", Paris time; the raw text when `at` is not a date. */
export function timeOfDay(at: string): string {
  const date = new Date(at);
  return Number.isNaN(date.getTime()) ? at : TIME.format(date);
}

/** "850 ms", "4,2 s", "2 min 05 s". */
export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) {
    return "";
  }
  if (ms < 1000) {
    return t.units.ms(Math.round(ms));
  }
  if (ms < 60_000) {
    const seconds = ms / 1000;
    const digits = seconds < 10 ? 1 : 0;
    return t.units.s(
      new Intl.NumberFormat(locale, {
        maximumFractionDigits: digits,
        minimumFractionDigits: digits,
      }).format(seconds),
    );
  }
  const total = Math.round(ms / 1000);
  return t.units.min(
    Math.floor(total / 60),
    String(total % 60).padStart(2, "0"),
  );
}

function sloDetail(marker: Extract<ReplayMarker, { type: "slo" }>): string {
  const parts: string[] = [];
  if (marker.gateway_error_rate_permille !== null) {
    parts.push(
      t.slo.errors(
        new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(
          marker.gateway_error_rate_permille / 10,
        ),
      ),
    );
  }
  if (marker.gateway_latency_p95_ms !== null) {
    parts.push(t.slo.latency(marker.gateway_latency_p95_ms));
  }
  return parts.join(" · ");
}

function phaseLabel(phase: Phase): string {
  return t.phases[phase];
}

/**
 * The lines of the timeline: the steps, with their titles, and the
 * markers, ordered by the round clock. At the same instant a marker comes
 * before a step: the phase a step opens is entered before it is played.
 */
export function timelineRows(
  steps: readonly ReplayStep[],
  titles: readonly string[],
  markers: readonly ReplayMarker[],
): TimelineRow[] {
  type Entry = {
    offset: number;
    order: number;
    row: Omit<TimelineRow, "untilNextMs">;
  };
  const entries: Entry[] = [];

  markers.forEach((marker, index) => {
    const row =
      marker.type === "phase"
        ? {
            tone: "referee" as const,
            who: actorLabel("referee"),
            what: phaseLabel(marker.phase),
            detail: "",
          }
        : {
            tone:
              marker.colour === "green" ? ("green" as const) : ("red" as const),
            who: t.slo.who,
            what: marker.colour === "green" ? t.slo.green : t.slo.red,
            detail: sloDetail(marker),
          };
    entries.push({
      offset: marker.offset_ms,
      order: 0,
      row: {
        key: `marker|${index}`,
        time: timeOfDay(marker.at),
        offsetMs: marker.offset_ms,
        stepIndex: null,
        modelMs: null,
        ...row,
      },
    });
  });

  steps.forEach((step, index) => {
    const modelMs = step.model_ms;
    entries.push({
      offset: step.offset_ms,
      order: 1,
      row: {
        key: step.key,
        time: timeOfDay(step.at),
        offsetMs: step.offset_ms,
        tone: step.actor,
        who: actorLabel(step.actor),
        what: titles[index] ?? "",
        detail: firstSentence(step.reasoning),
        stepIndex: index,
        modelMs: isCount(modelMs) ? modelMs : null,
      },
    });
  });

  entries.sort((a, b) => a.offset - b.offset || a.order - b.order);
  return entries.map(({ row }, index) => {
    const next = entries[index + 1];
    return {
      ...row,
      untilNextMs:
        next === undefined ? null : Math.max(0, next.offset - row.offsetMs),
    };
  });
}

/** The figures above the timeline. */
export type TimelineSummary = {
  /** From the fault applied to Blue's first step. */
  firstActionMs: number | null;
  /** From the fault applied to the correct diagnosis (recovering). */
  diagnosisMs: number | null;
  /** From the correct diagnosis to the end of the round. */
  recoveryMs: number | null;
  /** Model time of each side over the round; `null` when not reported. */
  modelMs: { red: number | null; blue: number | null };
};

function phaseAt(
  markers: readonly ReplayMarker[],
  phase: Phase,
): number | null {
  const marker = markers.find((m) => m.type === "phase" && m.phase === phase);
  return marker === undefined ? null : marker.offset_ms;
}

function since(start: number | null, end: number | null): number | null {
  return start === null || end === null || end < start ? null : end - start;
}

/** The durations that tell the story of the round at a glance. */
export function timelineSummary(
  steps: readonly ReplayStep[],
  markers: readonly ReplayMarker[],
): TimelineSummary {
  const applied = phaseAt(markers, "in_progress");
  const recovering = phaseAt(markers, "recovering");
  const finished = phaseAt(markers, "finished");
  const firstBlue = steps.find((step) => step.actor === "blue");
  const total = (side: "red" | "blue") => {
    const times = steps
      .filter((step) => step.actor === side)
      .map((step) => step.model_ms)
      .filter(isCount);
    return times.length === 0 ? null : times.reduce((sum, ms) => sum + ms, 0);
  };
  return {
    firstActionMs: since(applied, firstBlue?.offset_ms ?? null),
    diagnosisMs: since(applied, recovering),
    recoveryMs: since(recovering, finished),
    modelMs: { red: total("red"), blue: total("blue") },
  };
}
