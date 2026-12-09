/**
 * The rounds table of the Results screen: one line per round of the
 * matchup on screen, each linking to its replay (roadmap M8-11).
 */
import { messages } from "../../i18n/index.ts";
import type { BluePlayer, RedPlayer, RoundSummary } from "../../types/index.ts";

const t = messages.results.rounds;

/** One line of the rounds table. */
export type RoundRow = {
  id: string;
  number: number;
  /** "Latence réseau · tasks", with the second fault of a combined attack. */
  fault: string;
  /** The model that played Red, or the baseline; `null` when not recorded. */
  red: string | null;
  blue: string | null;
  winner: "red" | "blue" | null;
  /** The round is still being played. */
  running: boolean;
  detectionMs: number | null;
  recoveryMs: number | null;
  /** How many declarations Blue needed; 0 when it made none. */
  attempts: number;
  uselessActions: number;
  costMicroUsd: number;
};

function faultName(kind: string): string {
  const faults: Readonly<Record<string, string>> = messages.results.faults;
  return Object.hasOwn(faults, kind) ? (faults[kind] ?? kind) : kind;
}

function playerName(player: RedPlayer | BluePlayer): string {
  switch (player.kind) {
    case "ai":
      return player.model;
    case "random":
      return t.baselines.random;
    case "runbook":
      return t.baselines.runbook;
    default:
      return t.baselines.other;
  }
}

/** What Red applied, in words; a dash when nothing was applied yet. */
function faultOf(summary: RoundSummary): string {
  const { attack } = summary;
  if (attack === null) {
    return messages.results.none;
  }
  const first = t.fault(faultName(attack.kind), attack.target);
  return attack.second === undefined || attack.second === null
    ? first
    : `${first} + ${t.fault(faultName(attack.second.kind), attack.second.target)}`;
}

/** The rounds of a matchup, in the order they were played. */
export function roundRows(rounds: readonly RoundSummary[]): RoundRow[] {
  return [...rounds]
    .sort((a, b) => a.round.number - b.round.number)
    .map((summary) => ({
      id: summary.round.id,
      number: summary.round.number,
      fault: faultOf(summary),
      red: summary.players === null ? null : playerName(summary.players.red),
      blue: summary.players === null ? null : playerName(summary.players.blue),
      winner: summary.round.winner,
      running: summary.round.phase !== "finished",
      detectionMs: summary.detection_ms,
      recoveryMs: summary.recovery_ms,
      attempts: summary.diagnoses.length,
      uselessActions: summary.useless_actions,
      costMicroUsd: summary.usage.total.cost_micro_usd,
    }));
}
