/**
 * The steps of an agent's activity timeline, built from its tool calls as
 * the live store holds them (`ToolCallLive`): for each call, the command,
 * why the agent made it, what the referee ruled, what came back, what it
 * did to the score and what the thinking behind it cost.
 *
 * A sealed side (Red while its round is played, `agents/secrecy.ts`) has
 * {@link SealedStep}s instead, built from `selectSealedSteps`: when, and
 * whether it observed or acted, nothing more.
 */
import {
  formatCommand,
  toolTag,
  type ToolTag,
} from "../../../format/command.ts";
import type { ToolCallLive } from "../../../live/index.ts";
import type { GradedDiagnosis, Score } from "../../../types/index.ts";
import {
  entryClock,
  searchOutcome,
  type SearchOutcome,
} from "../searches/searchEntry.ts";

/**
 * The referee's word on a step, as its badge says it:
 * - `running`: allowed, no result yet;
 * - `allowed`: allowed and returned;
 * - `refused`: refused before anything ran;
 * - `failed`: allowed, and failed to run;
 * - `missing`: allowed, and the round ended without its result.
 */
export type Verdict = "running" | "allowed" | "refused" | "failed" | "missing";

/** An earlier observation a declaration rests on. */
export type Evidence = { seq: number; tag: ToolTag; command: string };

/** What a `declare` call claimed, on what, and how it was graded. */
export type Declaration = {
  /** The service and fault kind declared, as sent; `""` when missing. */
  service: string;
  kind: string;
  /**
   * The observations that ran since the previous declaration (or the start
   * of the round), newest last, at most {@link MAX_EVIDENCE}.
   */
  evidence: readonly Evidence[];
  /** How many observations there were, the ones not listed included. */
  evidenceCount: number;
  /** `null` until the referee's grade arrives. */
  graded: GradedDiagnosis | null;
};

export type Step = {
  seq: number;
  /** When the referee ruled on the call. */
  at: string;
  /** `at` on the round clock, `mm:ss`; `null` when not known. */
  clock: string | null;
  tag: ToolTag;
  command: string;
  /** What the agent wrote before the call; `""` for none. */
  reason: string;
  verdict: Verdict;
  outcome: SearchOutcome;
  /** Points of the round the call moved; `null` when none. */
  scoreDelta: Score | null;
  /** What the thinking behind the call cost, in millionths of a dollar. */
  spentMicroUsd: number;
  declaration: Declaration | null;
};

/** Most observations listed under a declaration. */
export const MAX_EVIDENCE = 4;

/** The badge of a call, from what followed it (`searchOutcome`). */
export function verdictOf(outcome: SearchOutcome): Verdict {
  switch (outcome.status) {
    case "pending":
      return "running";
    case "missing":
      return "missing";
    case "refused":
      return "refused";
    case "error":
      return "failed";
    case "ok":
    case "graded":
      return "allowed";
  }
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

/**
 * The steps of `tools`, oldest first. `openedAtMs` is the start of the
 * round clock; `roundOver` settles the calls still without a result.
 */
export function buildSteps(
  tools: readonly ToolCallLive[],
  openedAtMs: number | null,
  roundOver: boolean,
): Step[] {
  let observations: Evidence[] = [];
  return tools.map((entry) => {
    const { tool, args, verdict } = entry.call;
    const tag = toolTag(tool);
    const command = formatCommand(tool, args);
    const outcome = searchOutcome(entry, roundOver);
    let declaration: Declaration | null = null;

    if (tag === "declare") {
      declaration = {
        service: text(args.service),
        kind: text(args.kind),
        evidence: observations.slice(-MAX_EVIDENCE),
        evidenceCount: observations.length,
        graded: outcome.status === "graded" ? outcome.graded : null,
      };
      if (verdict.status === "allowed") {
        observations = [];
      }
    } else if (verdict.status === "allowed" && tag !== "action") {
      observations.push({ seq: entry.seq, tag, command });
    }

    return {
      seq: entry.seq,
      at: entry.at,
      clock: entryClock(entry.at, openedAtMs),
      tag,
      command,
      reason: entry.reason,
      verdict: verdictOf(outcome),
      outcome,
      scoreDelta: entry.scoreDelta,
      spentMicroUsd: entry.spentMicroUsd,
      declaration,
    };
  });
}

/** A step of a sealed side: when, and whether it observed or acted. */
export type SealedStep = {
  seq: number;
  at: string;
  clock: string | null;
  mode: "observe" | "act";
  status: "running" | "done" | "refused";
};

const MODES = new Set(["observe", "act"]);
const STATUSES = new Set(["running", "done", "refused"]);

/** The steps encoded by `selectSealedSteps`, oldest first. */
export function parseSealedSteps(
  encoded: string,
  openedAtMs: number | null,
): SealedStep[] {
  if (encoded === "") {
    return [];
  }
  return encoded.split(";").flatMap((part) => {
    const [seq, at, mode, status] = part.split("|");
    if (!MODES.has(mode) || !STATUSES.has(status)) {
      return [];
    }
    return [
      {
        seq: Number(seq),
        at,
        clock: entryClock(at, openedAtMs),
        mode: mode as SealedStep["mode"],
        status: status as SealedStep["status"],
      },
    ];
  });
}
