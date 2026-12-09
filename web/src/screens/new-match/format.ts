import { locale, messages } from "../../i18n/index.ts";

// Numbers of the New match screen, as text.

const units = messages.newMatch.units;

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;

/** At most one decimal: "1,5", "6". */
const ONE_DECIMAL = new Intl.NumberFormat(locale, {
  maximumFractionDigits: 1,
});

const CENTS = new Intl.NumberFormat(locale, {
  style: "currency",
  currency: "USD",
  currencyDisplay: "narrowSymbol",
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});

/**
 * The longest a round may last, as the rules show it: "10 min". A duration
 * that is not a whole number of minutes is given in seconds: "90 s".
 */
export function formatRoundDuration(ms: number): string {
  return ms % MINUTE_MS === 0
    ? units.minutes(ONE_DECIMAL.format(ms / MINUTE_MS))
    : units.seconds(ONE_DECIMAL.format(ms / 1000));
}

/**
 * How long a whole tournament is expected to last, as the summary shows it:
 * hours with one decimal at most, as in the mockup ("6 h", "1.5 h"), and
 * whole minutes under an hour ("45 min").
 */
export function formatTournamentDuration(ms: number): string {
  const minutes = Math.round(ms / MINUTE_MS);
  return minutes < 60
    ? units.minutes(String(minutes))
    : units.hours(ONE_DECIMAL.format(ms / HOUR_MS));
}

/**
 * An amount of API credits, in millionths of a US dollar, with its cents:
 * "$10.20", as the usage card of the Live screen shows money. An amount that
 * is not zero never reads "$0.00": under half a cent it is "<$0.01".
 */
export function formatCredits(microUsd: number): string {
  if (microUsd > 0 && microUsd < 5_000) {
    return `<${CENTS.format(0.01)}`;
  }
  // Rounded on whole cents, so half a cent goes up whatever the binary
  // fraction of the amount in dollars is.
  return CENTS.format(Math.round(microUsd / 10_000) / 100);
}
