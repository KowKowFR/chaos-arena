import { messages } from "../../i18n/index.ts";
import type { HeadToHead } from "../../types/index.ts";

const t = messages.results.headToHead;

/**
 * The sentence that names the winner of a match that swaps roles, or says
 * it is a draw.
 */
export function verdictOf(compared: HeadToHead): string {
  if (compared.winner === null) {
    return t.draw;
  }
  return t.winner(compared[compared.winner].player.model);
}
