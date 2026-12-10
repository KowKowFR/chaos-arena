import { messages } from "../i18n/index.ts";
import type { Side } from "../types/index.ts";

const t = messages.timing;

/** What a round took, for the tooltip of its cell. */
export type RoundTiming = {
  /** From the opening of the round to Red's attack. */
  attackMs: number | null;
  /** From Red's attack to the end of the round. */
  defenceMs: number | null;
  /** The longest a round may last. */
  limitMs: number | null;
  /** Who won; `null` while the round is played or without a winner. */
  winner: Side | null;
};

/** A duration as people say it: `48 s`, `1 min 04`, `10 min`. */
export function spokenDuration(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  if (minutes === 0) {
    return `${rest} s`;
  }
  return rest === 0
    ? `${minutes} min`
    : `${minutes} min ${String(rest).padStart(2, "0")}`;
}

/**
 * The times of a round in one line: how long Red took to attack, how long
 * Blue had, the limit, and whether Blue repaired in time. Empty when
 * nothing is known.
 */
export function timingText(timing: RoundTiming): string {
  const parts: string[] = [];
  if (timing.attackMs !== null) {
    parts.push(t.attack(spokenDuration(timing.attackMs)));
  }
  if (timing.defenceMs !== null) {
    const time = spokenDuration(timing.defenceMs);
    parts.push(
      timing.winner === "blue"
        ? t.repaired(time)
        : timing.winner === "red"
          ? t.notRepaired(time)
          : t.defence(time),
    );
  } else if (timing.attackMs !== null) {
    parts.push(t.pending);
  }
  if (timing.limitMs !== null && parts.length > 0) {
    parts.push(t.limit(spokenDuration(timing.limitMs)));
  }
  return parts.join(" · ");
}

/** A phase change of a round, as the live store keeps it. */
type PhaseAt = { phase: string; at: string };

/**
 * Red's and Blue's times from the phase changes of a live round: the attack
 * is applied when the round enters `in_progress`, and it ends at
 * `finished`.
 */
export function timingOfPhases(
  openedAt: string | null,
  phases: readonly PhaseAt[],
): Pick<RoundTiming, "attackMs" | "defenceMs"> {
  const at = (phase: string) =>
    phases.find((entry) => entry.phase === phase)?.at ?? null;
  const attacked = at("in_progress");
  const finished = at("finished");
  const between = (from: string | null, to: string | null) =>
    from === null || to === null
      ? null
      : Math.max(0, Date.parse(to) - Date.parse(from));
  return {
    attackMs: between(openedAt, attacked),
    defenceMs: between(attacked, finished),
  };
}
