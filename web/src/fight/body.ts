/**
 * The application seen as a human body, for people new to computing: each
 * part the arena really has is an organ (the CPU is the brain, the network
 * the nerves...), Red's fault hurts one of them, and Blue is the immune
 * system that heals it. Only public facts are used: the hit organ is named
 * once the round is over, like the attack itself; before that, the body
 * shows the symptoms the SLO reveals.
 */
import { messages } from "../i18n/index.ts";
import type {
  Attack,
  DiagnosisOutcome,
  FaultKind,
  SloSample,
  ToolName,
} from "../types/index.ts";
import { faultsOf } from "../types/index.ts";
import type { BlueCall } from "./callouts.ts";
import { MAX_ERROR_RATE, MAX_LATENCY_P95_MS } from "./story.ts";

const t = messages.fight.body;

/** The organs of the body: one per part of the application. */
export const organs = [
  "brain",
  "shortMemory",
  "longMemory",
  "nerves",
  "skin",
  "cells",
  "dna",
  "vitals",
] as const;

export type Organ = (typeof organs)[number];

/** The organ each fault hurts. */
export const ORGAN_OF_FAULT: Record<FaultKind, Organ> = {
  cpu_stress: "brain",
  memory_stress: "shortMemory",
  network_latency: "nerves",
  packet_loss: "nerves",
  http_error: "cells",
  pod_kill: "cells",
  scale_to_zero: "cells",
  bad_config: "dna",
};

/** What Blue's tools are, for the immune system. */
const CARE_OF_TOOL: Partial<Record<ToolName, keyof typeof t.care>> = {
  promql: "pulse",
  pods: "exam",
  describe: "exam",
  events: "episodes",
  logs: "memories",
  rollout_history: "dnaHistory",
  restart: "sleep",
  scale: "regrow",
  rollback: "dnaRepair",
  set_memory_limit: "moreMemory",
};

export type BodyInput = {
  slo: SloSample | null;
  lastCall: BlueCall | null;
  lastDiagnosis: DiagnosisOutcome | null;
  /** Red's attack, once the round is over; `null` before. */
  revealed: Attack | null;
};

export type BodyState = {
  /** The organs hurt by the attack, once it is revealed. */
  hit: Organ[];
  /** What the body feels, read from the SLO: fever, slow nerves... */
  symptoms: string[];
  /** Whether the vital signs are bad. */
  unwell: boolean;
  /** What Blue, the immune system, is doing; `null` before it acts. */
  care: string | null;
  /** Whether Blue is reading the logs: the memory drawers open. */
  drawersOpen: boolean;
};

/** The body of the application, from the public facts of the round. */
export function bodyState(input: BodyInput): BodyState {
  const hit =
    input.revealed === null
      ? []
      : [
          ...new Set(
            faultsOf(input.revealed).map((fault) => ORGAN_OF_FAULT[fault.kind]),
          ),
        ];
  const symptoms: string[] = [];
  const errors = input.slo?.gateway_error_rate ?? null;
  const latency = input.slo?.gateway_latency_p95_ms ?? null;
  if (latency !== null && latency > MAX_LATENCY_P95_MS) {
    symptoms.push(t.symptoms.slow);
  }
  if (errors !== null && errors > MAX_ERROR_RATE) {
    symptoms.push(t.symptoms.pain);
  }
  const unwell = symptoms.length > 0;
  let care: string | null = null;
  const call = input.lastCall;
  if (input.lastDiagnosis !== null) {
    care = t.diagnosis[input.lastDiagnosis];
  } else if (call !== null) {
    const kind = CARE_OF_TOOL[call.tool];
    care = call.refused
      ? t.care.refused
      : kind === undefined
        ? t.care.other
        : t.care[kind];
  }
  return {
    hit,
    symptoms,
    unwell,
    care,
    drawersOpen: call?.tool === "logs" && !call.refused,
  };
}
