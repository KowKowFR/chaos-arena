/**
 * What the rounds strip shows, computed from what the live store holds.
 *
 * The store keeps the few most recent rounds only, and the stream does not
 * say how many rounds the tournament has. The strip therefore has one cell
 * per round known to exist, from round 1 to the current one: the rounds the
 * store holds with their result, the earlier ones as `unknown`. Cells after
 * the current round appear when `total` is given, which waits for the API.
 */
import type { LiveState } from "../../../live/index.ts";
import { timingOfPhases } from "../../../rules/timing.ts";
import type { RoundId, Side, TournamentId } from "../../../types/index.ts";

/** What the strip reads of one round. */
export type RoundSummary = {
  id: RoundId;
  tournamentId: TournamentId | null;
  /** Position in the tournament, starting at 1. */
  number: number | null;
  winner: Side | null;
  finished: boolean;
  /** Red's time to attack, Blue's time on the round (`rules/timing.ts`). */
  attackMs: number | null;
  defenceMs: number | null;
};

/**
 * - `red`, `blue`: finished, won by that side;
 * - `no_winner`: finished without a winner;
 * - `playing`: the round in flight;
 * - `unknown`: played, but its result is not in the store;
 * - `upcoming`: not played yet.
 */
export type CellState = Side | "no_winner" | "playing" | "unknown" | "upcoming";

export type RoundCell = {
  number: number;
  state: CellState;
  attackMs?: number | null;
  defenceMs?: number | null;
  winner?: Side | null;
};

/**
 * A selector for the summaries of the rounds the store holds, oldest first.
 * It answers with the same array as long as no summary changed, so a
 * component reading through it renders when a round opens or finishes and
 * not on every event. One instance per component: keep it in `useState`.
 */
export function createRoundSummariesSelector(): (
  state: LiveState,
) => readonly RoundSummary[] {
  let last: readonly RoundSummary[] = [];
  return (state) => {
    const next = state.roundOrder.map((id): RoundSummary => {
      const round = state.rounds[id];
      const timing = timingOfPhases(round.openedAt, round.phases);
      return {
        ...timing,
        id,
        tournamentId: round.tournamentId,
        number: round.number,
        winner: round.winner,
        finished: round.phase === "finished",
      };
    });
    const same =
      next.length === last.length &&
      next.every((summary, index) => {
        const previous = last[index];
        return (
          summary.id === previous.id &&
          summary.tournamentId === previous.tournamentId &&
          summary.number === previous.number &&
          summary.winner === previous.winner &&
          summary.finished === previous.finished &&
          summary.attackMs === previous.attackMs &&
          summary.defenceMs === previous.defenceMs
        );
      });
    if (!same) {
      last = next;
    }
    return last;
  };
}

/**
 * The cells of the strip, from round 1 up, for the tournament of the current
 * round. `rounds` is oldest first, its last entry being the current round.
 * `total` is the number of rounds of the tournament, `null` while it is not
 * known.
 */
export function roundCells(
  rounds: readonly RoundSummary[],
  total: number | null = null,
): RoundCell[] {
  const current = rounds.at(-1);
  const byNumber = new Map<number, RoundSummary>();
  for (const round of rounds) {
    // The store may still hold the last rounds of the previous tournament.
    if (round.number !== null && round.tournamentId === current?.tournamentId) {
      byNumber.set(round.number, round);
    }
  }
  if (byNumber.size === 0) {
    return [];
  }
  const latest = Math.max(...byNumber.keys());
  const count = Math.max(latest, total ?? 0);

  return Array.from({ length: count }, (_, index): RoundCell => {
    const number = index + 1;
    const round = byNumber.get(number);
    if (round === undefined) {
      return { number, state: number < latest ? "unknown" : "upcoming" };
    }
    // The times, only when one is known: a cell is then its tooltip too.
    const timing =
      round.attackMs === null && round.defenceMs === null
        ? {}
        : {
            attackMs: round.attackMs,
            defenceMs: round.defenceMs,
            winner: round.winner,
          };
    if (round.finished) {
      return { number, state: round.winner ?? "no_winner", ...timing };
    }
    // A round that was left without its end having been received is not
    // being played any more, and its result is not known.
    return {
      number,
      state: round === current ? "playing" : "unknown",
      ...timing,
    };
  });
}

/**
 * Rounds won by each side, or `null` when the result of a played round is
 * missing: a partial count would pass for the score of the tournament.
 */
export function roundsWon(
  cells: readonly RoundCell[],
): Record<Side, number> | null {
  if (cells.length === 0 || cells.some((cell) => cell.state === "unknown")) {
    return null;
  }
  const won = (side: Side) =>
    cells.filter((cell) => cell.state === side).length;
  return { red: won("red"), blue: won("blue") };
}
