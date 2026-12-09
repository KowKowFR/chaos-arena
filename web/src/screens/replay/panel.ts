/**
 * The code panel of the step card (design/reference/05-replay.dc.html): the
 * call sent to the referee, and what came back.
 *
 * A call is printed as the Live screen prints it (src/format/command.ts),
 * with the same kind tag and the same command, so that a spectator
 * recognises it. An output keeps its line breaks and is made safe to print
 * (src/format/text.ts); it is always text, never markup.
 */
import { formatCommand, toolTag, type ToolTag } from "../../format/command.ts";
import { multiLine } from "../../format/text.ts";
import { messages } from "../../i18n/index.ts";
import type { RoundStep } from "../../types/index.ts";
import { faultLabel, gradeLabel, plain, reasonLabel } from "./labels.ts";
import { gradedDiagnosis } from "./steps.ts";

const t = messages.replay.panel;

/** Longest message of a refusal printed. */
const MAX_MESSAGE_CHARS = 300;

/** The color of a grade; `unknown` for one this build has no word for. */
export type GradeTone = "correct" | "partial" | "wrong" | "unknown";

/**
 * What came back from a call:
 * - `running`: allowed, the round is played and the result is not in yet;
 * - `missing`: allowed, and the round ended without a result in the log;
 * - `refused`: the referee refused it, so nothing ran;
 * - `error`: it was allowed but failed to run; `output` says why;
 * - `graded`: a diagnosis, with its grade and the referee's output;
 * - `ok`: it ran and returned `output`, empty if it printed nothing.
 */
export type PanelResult =
  | { status: "running" }
  | { status: "missing" }
  | { status: "refused"; text: string }
  | { status: "error"; output: string }
  | {
      status: "graded";
      tone: GradeTone;
      grade: string;
      detail: string;
      output: string;
    }
  | { status: "ok"; output: string };

export type StepPanel =
  | {
      type: "call";
      tag: ToolTag;
      command: string;
      result: PanelResult;
    }
  | {
      type: "attack";
      command: string;
      /** Red's reason for the attack; `null` when it gave none. */
      why: string | null;
    };

type Json = Readonly<Record<string, unknown>>;

function objectOf(value: unknown): Json {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Json)
    : {};
}

/** An output or a reason as printed: its line breaks kept, its end trimmed. */
function block(value: unknown): string {
  return multiLine(typeof value === "string" ? value : "").trimEnd();
}

function gradeTone(grade: unknown): GradeTone {
  return grade === "correct" || grade === "partial" || grade === "wrong"
    ? grade
    : "unknown";
}

/** "Packet loss on tasks · attempt 1 · 2 attempts left". */
function gradedDetail(graded: Json): string {
  const declared = objectOf(graded.diagnosis);
  const left = graded.attempts_left;
  return t.graded(
    t.diagnosis(faultLabel(declared.kind), plain(declared.service)),
    t.attempt(plain(graded.attempt, 6)),
    t.attemptsLeft(
      typeof left === "number" && Number.isSafeInteger(left) && left > 0
        ? left
        : 0,
    ),
  );
}

function callResult(
  step: Extract<RoundStep, { type: "tool_call" }>,
  roundOver: boolean,
): PanelResult {
  const { verdict } = step.call;
  if (verdict.status === "refused") {
    return {
      status: "refused",
      text: t.refusal(
        reasonLabel(verdict.reason),
        plain(verdict.message, MAX_MESSAGE_CHARS),
      ),
    };
  }
  const { result } = step;
  if (result === null) {
    return { status: roundOver ? "missing" : "running" };
  }
  const output = block(result.output);
  if (result.is_error === true) {
    return { status: "error", output };
  }
  const graded = gradedDiagnosis(result);
  if (graded !== null) {
    return {
      status: "graded",
      tone: gradeTone(graded.outcome),
      grade: gradeLabel(graded.outcome),
      detail: gradedDetail(graded),
      output,
    };
  }
  return { status: "ok", output };
}

/**
 * The panel of `step`, or `null` for the end of the round, which is no
 * call. The attack is printed as on the Live screen's Red card:
 * `type=packet_loss target=notifier intensity=30`, then Red's reason.
 */
export function stepPanel(
  step: RoundStep,
  roundOver: boolean,
): StepPanel | null {
  switch (step.type) {
    case "tool_call":
      return {
        type: "call",
        tag: toolTag(step.call.tool),
        command: formatCommand(step.call.tool, step.call.args),
        result: callResult(step, roundOver),
      };
    case "attack": {
      const attack = objectOf(step.attack);
      const why = block(attack.justification).trim();
      const line = (fault: Json) =>
        t.attackLine(
          plain(fault.kind),
          plain(fault.target),
          typeof fault.intensity === "number" &&
            Number.isFinite(fault.intensity)
            ? fault.intensity
            : null,
        );
      // A combined attack carries its second fault in `second`.
      const second =
        typeof attack.second === "object" && attack.second !== null
          ? objectOf(attack.second)
          : null;
      return {
        type: "attack",
        command:
          second === null
            ? line(attack)
            : t.attackLines(line(attack), line(second)),
        why: why === "" ? null : why,
      };
    }
    case "finished":
      return null;
  }
}
