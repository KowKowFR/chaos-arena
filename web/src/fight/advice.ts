/**
 * "How to defend better" after a round: what would have countered Red's
 * attack (a resilience improvement per fault kind), and why Blue did not do
 * it, telling a rule of the game apart from a mistake of the AI.
 *
 * Deterministic: it reads the facts of the round only. The model-written
 * analysis of the round, when there is one, is shown next to it.
 */
import { messages } from "../i18n/index.ts";
import type {
  Attack,
  Defences,
  DiagnosisOutcome,
  FaultKind,
  Side,
} from "../types/index.ts";
import { faultsOf } from "../types/index.ts";
import { DEFENCE_KEYS, NO_DEFENCES, parries } from "../rules/defences.ts";

const t = messages.fight.advice;

export type AdviceInput = {
  attack: Attack;
  winner: Side | null;
  /** The grades of Blue's diagnoses, in order. */
  diagnoses: DiagnosisOutcome[];
  /** How many tool calls Blue made. */
  blueActions: number;
  /** Whether the referee saw the SLO turn red; `null` when unknown. */
  detected: boolean | null;
  /** Whether the attack hurt the application; `null` when unknown. */
  effective: boolean | null;
  /** How long the application suffered before the repair, if known. */
  recoveryMs: number | null;
  /** The preventive defences of the match, when known. */
  defences?: Defences;
  /** The referee ruled the attack parried by the defences. */
  parried?: boolean;
};

export type Reason = { kind: "rule" | "mistake" | "fine"; text: string };

export type Advice = {
  /** What would have countered the attack, one line per fault kind. */
  counters: string[];
  /** Why it was not done, rules of the game first. */
  reasons: Reason[];
};

/** The faults of `attack`, each kind once. */
function kindsOf(attack: Attack): FaultKind[] {
  return [...new Set(faultsOf(attack).map((fault) => fault.kind))];
}

/**
 * The defences of the game against the attack: on for this match and
 * absorbing it, or to tick in « Lancer un match », or none.
 */
function inGame(input: AdviceInput): string[] {
  const faults = faultsOf(input.attack);
  if (
    input.parried === true ||
    (faults.length > 0 &&
      faults.every((fault) =>
        parries(input.defences, fault.kind, fault.target),
      ))
  ) {
    return [t.inGame.parried];
  }
  const keys = [
    ...new Set(
      faults.flatMap((fault) =>
        DEFENCE_KEYS.filter((key) =>
          parries({ ...NO_DEFENCES, [key]: true }, fault.kind, fault.target),
        ),
      ),
    ),
  ].filter((key) => input.defences?.[key] !== true);
  if (keys.length === 0) {
    return [];
  }
  return [t.inGame.tick(keys.map((key) => messages.defences.items[key].label))];
}

/** The advice for the round in `input`. */
export function defenceAdvice(input: AdviceInput): Advice {
  const counters = kindsOf(input.attack).map((kind) => t.counters[kind]);
  counters.push(...inGame(input));
  const reasons: Reason[] = [{ kind: "rule", text: t.rule }];

  if (input.effective === false) {
    reasons.push({ kind: "fine", text: t.ineffective });
  }
  const wrong = input.diagnoses.filter((grade) => grade === "wrong").length;
  const partial = input.diagnoses.includes("partial");
  const correct = input.diagnoses.includes("correct");

  if (input.winner === "blue" || correct) {
    reasons.push({
      kind: "fine",
      text:
        input.recoveryMs === null
          ? t.found
          : t.foundAfter(Math.max(1, Math.round(input.recoveryMs / 1000))),
    });
  } else if (input.blueActions === 0) {
    reasons.push({ kind: "mistake", text: t.idle });
  } else if (input.detected === false) {
    reasons.push({ kind: "mistake", text: t.missed });
  } else if (input.diagnoses.length === 0) {
    reasons.push({ kind: "mistake", text: t.noDiagnosis });
  }
  if (wrong > 0) {
    reasons.push({ kind: "mistake", text: t.wrong(wrong) });
  }
  if (partial && !correct) {
    reasons.push({ kind: "mistake", text: t.partial });
  }
  return { counters, reasons };
}
