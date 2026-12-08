/**
 * The header of a replay (design/reference/05-replay.dc.html): the line
 * above the title, the title, and two pills, the winner and the fault.
 *
 * The mockup's title, "Why Blue lost this round", is the title of one
 * outcome. It follows the winner of the round here, which is the referee's
 * rule (`round.winner`), and the outcome where it says more.
 */
import { messages } from "../../i18n/index.ts";
import type { RoundSummary } from "../../types/index.ts";
import { faultLabel, plain } from "./labels.ts";

const t = messages.replay;

/** Red and blue are the sides; neutral is grey. */
export type PillTone = "red" | "blue" | "neutral";

export type ReplayHeader = {
  /** "Replay · Round 02". */
  eyebrow: string;
  heading: string;
  winner: { label: string; tone: PillTone };
  fault: string;
  /**
   * The round is still being played: the log holds Blue's steps only, no
   * attack and no analysis, and the API layer keeps refreshing it.
   */
  running: boolean;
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

function heading(running: boolean, winner: unknown, outcome: unknown): string {
  if (running) {
    return t.headings.running;
  }
  // A stopped round has no winner: it was cut short, neither won nor lost.
  if (outcome === "stopped") {
    return t.headings.stopped;
  }
  switch (winner) {
    case "red":
      return t.headings.lost;
    case "blue":
      return outcome === "attack_timed_out"
        ? t.headings.forfeit
        : t.headings.won;
    default:
      return t.headings.noWinner;
  }
}

function winnerPill(running: boolean, winner: unknown): ReplayHeader["winner"] {
  if (running) {
    return { label: t.winner.running, tone: "neutral" };
  }
  switch (winner) {
    case "red":
      return { label: t.winner.red, tone: "red" };
    case "blue":
      return { label: t.winner.blue, tone: "blue" };
    default:
      return { label: t.winner.none, tone: "neutral" };
  }
}

function faultPill(running: boolean, attack: unknown): string {
  if (running) {
    return t.secretAttack;
  }
  const sheet = objectOf(attack);
  const kind = nonBlank(sheet.kind);
  const target = nonBlank(sheet.target);
  return kind === null || target === null
    ? t.noAttack
    : t.fault(faultLabel(kind), plain(target));
}

/** Whether the round of `summary` is still being played. */
export function isRunning(summary: RoundSummary): boolean {
  const phase: unknown = objectOf(summary.round).phase;
  // As the API layer decides whether to keep refreshing (src/api/policy.ts).
  return phase !== undefined && phase !== "finished";
}

/**
 * The header of the replay of `summary`:
 *
 * | Round | Title | Winner pill | Fault pill |
 * | --- | --- | --- | --- |
 * | being played | This round is still being played | In progress | Fault hidden until the end |
 * | won by Red (`in_progress_timed_out`, `recovering_timed_out`) | Why Blue lost this round | Won by Red | the attack |
 * | won by Blue, `recovered` | How Blue won this round | Won by Blue | the attack |
 * | won by Blue, `attack_timed_out` | Why Red forfeited this round | Won by Blue | No attack applied |
 * | no winner (`open_timed_out`) | Why this round had no winner | No winner | No attack applied |
 * | `stopped` (no winner) | This round was stopped | No winner | the attack, or No attack applied |
 */
export function replayHeader(summary: RoundSummary): ReplayHeader {
  const round = objectOf(summary.round);
  const running = isRunning(summary);
  const number = round.number;
  return {
    eyebrow:
      typeof number === "number" && Number.isSafeInteger(number) && number >= 0
        ? t.eyebrowRound(String(number).padStart(2, "0"))
        : t.eyebrow,
    heading: heading(running, round.winner, summary.outcome),
    winner: winnerPill(running, round.winner),
    fault: faultPill(running, summary.attack),
    running,
  };
}
