/**
 * The text of the step card, under its title: what the actor's agent wrote
 * on its way to the step, exactly as it wrote it, made safe to print and
 * never parsed as markup.
 *
 * The referee writes nothing (docs/read-api.md, `reasoning`). For the end
 * of the round the text says what the referee ruled, from the outcome, and
 * reveals Red's answer sheet, as the mockup's last step does.
 */
import { multiLine } from "../../format/text.ts";
import { messages } from "../../i18n/index.ts";
import type { RoundStep } from "../../types/index.ts";
import { faultLabel, plain } from "./labels.ts";

const t = messages.replay.statement;

/**
 * - `reasoning`: the agent's own words;
 * - `ruling`: the referee's ruling, written by the screen from the log;
 * - `none`: the agent wrote nothing before this step.
 */
export type Statement = {
  kind: "reasoning" | "ruling" | "none";
  text: string;
};

type Json = Readonly<Record<string, unknown>>;

function objectOf(value: unknown): Json {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Json)
    : {};
}

function nonBlank(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value.trim() : null;
}

function ruling(outcome: unknown, attack: unknown): string {
  const said =
    typeof outcome === "string" && Object.hasOwn(t.ruling, outcome)
      ? t.ruling[outcome as keyof typeof t.ruling]
      : t.over;
  const sheet = objectOf(attack);
  const kind = nonBlank(sheet.kind);
  const target = nonBlank(sheet.target);
  return kind === null || target === null
    ? said
    : `${said} ${t.answerSheet(faultLabel(kind), plain(target))}`;
}

/**
 * The text of `step`. `attack` is Red's answer sheet from the summary of
 * the round, `null` when the round had none or is not over.
 */
export function stepStatement(step: RoundStep, attack: unknown): Statement {
  if (step.type === "finished") {
    return { kind: "ruling", text: ruling(step.outcome, attack) };
  }
  const reasoning = multiLine(step.reasoning).trim();
  return reasoning === ""
    ? { kind: "none", text: t.none }
    : { kind: "reasoning", text: reasoning };
}
