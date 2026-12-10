/**
 * The two bubbles over the fight: what Red's attack really does to the
 * application (its damage, read from the SLO), and what Blue just did (its
 * latest tool call, or the grade of its diagnosis). Red's answer sheet is
 * named only once the round is over.
 */
import { messages } from "../i18n/index.ts";
import type {
  Attack,
  DiagnosisOutcome,
  SloSample,
  ToolName,
} from "../types/index.ts";
import { faultsOf } from "../types/index.ts";
import {
  MAX_ERROR_RATE,
  MAX_LATENCY_P95_MS,
  type FightMoment,
} from "./story.ts";

const t = messages.fight.callouts;
const faultNames = messages.fight.faults;

/** Blue's latest tool call, as the bubble needs it. */
export type BlueCall = {
  tool: ToolName;
  /** The service the call is about, when it names one. */
  service: string | null;
  refused: boolean;
};

export type CalloutInput = {
  moment: FightMoment;
  slo: SloSample | null;
  lastCall: BlueCall | null;
  lastDiagnosis: DiagnosisOutcome | null;
  /** Red's attack, once the round is over; `null` before. */
  revealed: Attack | null;
};

export type Callouts = { red: string | null; blue: string | null };

/** "2,2 s" or "480 ms". */
export function latencyText(ms: number): string {
  if (ms >= 1000) {
    return `${(ms / 1000).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} s`;
  }
  return `${Math.round(ms)} ms`;
}

/** What the SLO says the attack does, or `null` when nothing shows. */
export function damageOf(sample: SloSample | null): string | null {
  if (sample === null) {
    return null;
  }
  const parts: string[] = [];
  const latency = sample.gateway_latency_p95_ms;
  if (latency !== null && latency > MAX_LATENCY_P95_MS) {
    parts.push(t.slow(latencyText(latency)));
  }
  const errors = sample.gateway_error_rate;
  if (errors !== null && errors > MAX_ERROR_RATE) {
    parts.push(
      t.errors(
        (errors * 100).toLocaleString("fr-FR", { maximumFractionDigits: 1 }),
      ),
    );
  }
  return parts.length === 0 ? null : t.damage(parts.join(" · "));
}

/** The service a tool call names, if any. */
export function serviceOfArgs(args: Record<string, unknown>): string | null {
  for (const key of ["service", "target", "deployment"]) {
    const value = args[key];
    if (typeof value === "string" && value !== "") {
      return value;
    }
  }
  return null;
}

/** What Blue's call does, in plain words. */
export function callText(call: BlueCall): string {
  if (call.refused) {
    return t.refused;
  }
  const tools = t.tools as Record<string, (service: string) => string>;
  const phrase = tools[call.tool] ?? t.tools.other;
  return phrase(call.service ?? t.theApp);
}

function revealedText(attack: Attack): string {
  return faultsOf(attack)
    .map((fault) => t.fault(faultNames[fault.kind], fault.target))
    .join(" + ");
}

function redCallout(input: CalloutInput): string | null {
  switch (input.moment) {
    case "attack":
      return t.launched;
    case "suffering":
    case "wrongGuess":
      return damageOf(input.slo) ?? t.launched;
    case "counter":
      return t.parried;
    case "redWins":
    case "blueWins":
      return input.revealed === null ? null : revealedText(input.revealed);
    default:
      return null;
  }
}

function blueCallout(input: CalloutInput): string | null {
  switch (input.moment) {
    case "counter":
      return t.diagnosis.correct;
    case "wrongGuess":
      return t.diagnosis[input.lastDiagnosis ?? "wrong"];
    case "blueWins":
      return t.repaired;
    case "redWins":
      return t.tooLate;
    case "suffering":
      return input.lastCall === null ? t.takesHit : callText(input.lastCall);
    case "investigating":
    case "attack":
      return input.lastCall === null ? null : callText(input.lastCall);
    default:
      return null;
  }
}

/** The bubbles over Red and Blue for `input`. */
export function callouts(input: CalloutInput): Callouts {
  return { red: redCallout(input), blue: blueCallout(input) };
}
