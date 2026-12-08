import { messages } from "../../i18n/index.ts";

// Numbers of the New match screen, as text.

const t = messages.newMatch;

const MINUTE_MS = 60_000;

/** At most one decimal: "1.5", "6". */
const ONE_DECIMAL = new Intl.NumberFormat("en-US", {
  maximumFractionDigits: 1,
});

/**
 * The longest a round may last, as the rules show it: "10 min". A duration
 * that is not a whole number of minutes is given in seconds: "90 s".
 */
export function formatRoundDuration(ms: number): string {
  return ms % MINUTE_MS === 0
    ? t.rules.minutes(ONE_DECIMAL.format(ms / MINUTE_MS))
    : t.rules.seconds(ONE_DECIMAL.format(ms / 1000));
}
