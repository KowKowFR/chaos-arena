import { messages } from "../../i18n/index.ts";
import type {
  ModelCatalogue,
  Side,
  TournamentConfig,
} from "../../types/index.ts";
import type { TournamentEstimate } from "./estimate.ts";
import { formatCredits, formatTournamentDuration } from "./format.ts";
import { baselines, findModel } from "./models.ts";

// The words of the summary bar (design/DESIGN.md §6.3, item 4):
// "Red model vs Blue model · N rounds · about X h · estimated credits".

const t = messages.newMatch;

/**
 * How the summary names a side: its model without the family name, as the
 * mockup does ("Sonnet 5.5"), or its baseline ("Random Red"). A model the
 * catalogue does not know is named by its id.
 */
export function playerLabel(
  catalogue: ModelCatalogue,
  config: TournamentConfig,
  side: Side,
): string {
  const player = config[side];
  if (player.kind !== "ai") {
    return t.baselines[baselines[side]].name;
  }
  const name = findModel(catalogue, player.model)?.name ?? player.model;
  return name.replace(/^Claude /, "");
}

/** The second line of the summary, and whether it shows an estimate. */
export interface EstimateLine {
  /** "20 rounds · about 6 h · about $10.20 in credits". */
  text: string;
  /**
   * The line shows an estimated number: the amber "Estimate" badge goes
   * with it (design/DESIGN.md §1, honest data).
   */
  estimated: boolean;
}

/**
 * The number of rounds and what they are expected to take. A number the
 * catalogue cannot estimate is said to be missing rather than guessed, and
 * credits that no side consumes are said to be none.
 */
export function estimateLine(
  rounds: number,
  { duration_ms: duration, credits_micro_usd: credits }: TournamentEstimate,
): EstimateLine {
  const parts = [
    t.summary.rounds(rounds),
    duration === null
      ? t.summary.noDuration
      : t.summary.duration(formatTournamentDuration(duration)),
    credits === null
      ? t.summary.creditsUnknown
      : credits === 0
        ? t.summary.noCredits
        : t.summary.credits(formatCredits(credits)),
  ];
  return {
    text: parts.join(" · "),
    estimated: duration !== null || (credits !== null && credits > 0),
  };
}
