/**
 * The words of the traffic map: its numbers as text, the note under it, its
 * text alternative and what a screen reader is told when a state changes.
 */
import { locale, messages } from "../../../i18n/index.ts";
import type { Attack } from "../../../types/index.ts";
import {
  SERVICES,
  type ErrorReading,
  type ServiceReading,
  type TrafficState,
} from "./trafficState.ts";

const t = messages.live.traffic;

/** Without a new sample for this long, the map shows a past state. */
export const STALE_AFTER_MS = 10_000;

const percent = new Intl.NumberFormat(locale, {
  style: "percent",
  maximumFractionDigits: 1,
});

/** "640 ms". */
export function formatMs(value: number): string {
  return t.ms(String(Math.round(value)));
}

/** "+542 ms": a change of latency, with its sign. */
export function formatDeltaMs(delta: number): string {
  const rounded = Math.round(delta);
  return `${rounded < 0 ? "−" : "+"}${formatMs(Math.abs(rounded))}`;
}

/** "4.1%": a ratio between 0 and 1 as a percentage. */
export function formatPercent(ratio: number): string {
  return percent.format(ratio);
}

/** Which sentence goes under the map. */
export type TrafficNote =
  "noRound" | "noSample" | "stale" | "noBaseline" | "legend";

/**
 * The note under the map: why it is empty or frozen, or else how to read
 * its red. The legend only shows once something is rated.
 */
export function trafficNote(
  hasRound: boolean,
  traffic: TrafficState,
  stale: boolean,
): TrafficNote {
  if (!hasRound) {
    return "noRound";
  }
  if (!traffic.sampled) {
    return "noSample";
  }
  if (stale) {
    return "stale";
  }
  const rated = [...Object.values(traffic.services), traffic.errors].some(
    (reading) => reading.baseline !== null,
  );
  return rated ? "legend" : "noBaseline";
}

function describeService(name: string, reading: ServiceReading): string {
  const { status, value, delta } = reading;
  if (value === null) {
    return t.summary.service.silent(name);
  }
  if (status === "slow" && delta !== null) {
    return t.summary.service.slow(name, formatMs(value), formatMs(delta));
  }
  return status === "ok"
    ? t.summary.service.ok(name, formatMs(value))
    : t.summary.service.unrated(name, formatMs(value));
}

function describeErrors(reading: ErrorReading): string {
  const { status, value, baseline } = reading;
  if (value === null) {
    return t.summary.errors.silent;
  }
  if (status === "high" && baseline !== null) {
    return t.summary.errors.high(formatPercent(value), formatPercent(baseline));
  }
  return status === "ok"
    ? t.summary.errors.ok(formatPercent(value))
    : t.summary.errors.unrated(formatPercent(value));
}

/**
 * The text alternative of the diagram: who calls whom and the situation of
 * each service with its numbers. `attack` is Red's answer sheet, which the
 * store only hands over once the round is finished.
 */
export function describeTraffic(
  hasRound: boolean,
  traffic: TrafficState,
  stale: boolean,
  attack:
    (Pick<Attack, "kind" | "target"> & Partial<Pick<Attack, "second">>) | null,
): string {
  if (!hasRound) {
    return `${t.summary.topology} ${t.summary.noRound}`;
  }
  if (!traffic.sampled) {
    return `${t.summary.topology} ${t.summary.noSample}`;
  }
  return [
    t.summary.topology,
    stale && t.summary.stale(STALE_AFTER_MS / 1000),
    ...SERVICES.map((name) => describeService(name, traffic.services[name])),
    describeErrors(traffic.errors),
    t.summary.postgres,
    ...(attack === null
      ? []
      : [attack, ...(attack.second === undefined ? [] : [attack.second])].map(
          (fault) =>
            t.summary.attacked(fault.target, messages.live.faults[fault.kind]),
        )),
  ]
    .filter((sentence) => sentence !== false)
    .join(" ");
}

/**
 * What a screen reader is told as the round goes: the state of each series,
 * without its numbers, so that the sentence only changes when a state does
 * and not with every sample. Empty before the first sample.
 */
export function announceTraffic(traffic: TrafficState): string {
  if (!traffic.sampled) {
    return "";
  }
  const services = SERVICES.map((name) =>
    t.announce.service(name, t.status[traffic.services[name].status]),
  );
  return [
    ...services,
    t.announce.errors(t.errors.status[traffic.errors.status]),
  ].join(" ");
}
