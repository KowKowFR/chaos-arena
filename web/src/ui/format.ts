/**
 * Numbers and amounts as the screens write them, in the locale of the UI
 * (fr-FR). Money stays in US dollars: "0,61 $".
 *
 * Money travels as integer millionths of a US dollar (`_micro_usd` in the
 * read API) and stays an integer until it is written here, so that a total
 * is exactly the sum of its parts.
 */
import { locale } from "../i18n/index.ts";

const COUNT = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 });
const CENTS = new Intl.NumberFormat(locale, {
  style: "currency",
  currency: "USD",
  currencyDisplay: "narrowSymbol",
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
const DOLLARS = new Intl.NumberFormat(locale, {
  style: "currency",
  currency: "USD",
  currencyDisplay: "narrowSymbol",
  maximumFractionDigits: 0,
});

/** "12 345". */
export function formatCount(count: number): string {
  return COUNT.format(count);
}

/**
 * An amount in millionths of a US dollar as "0,25 $". An amount that is not
 * zero never reads "0,00 $": below half a cent it is "<0,01 $".
 */
export function formatUsd(microUsd: number): string {
  if (microUsd > 0 && microUsd < 5000) {
    return `<${CENTS.format(0.01)}`;
  }
  // Rounded to whole cents on integers: half a cent goes up, whatever the
  // binary fraction of the amount in dollars is.
  return CENTS.format(Math.round(microUsd / 10_000) / 100);
}

/** A round amount without its cents ("100 $"), any other as `formatUsd`. */
export function formatUsdShort(microUsd: number): string {
  return microUsd % 1_000_000 === 0
    ? DOLLARS.format(microUsd / 1_000_000)
    : formatUsd(microUsd);
}
