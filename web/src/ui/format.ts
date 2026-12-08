/**
 * Numbers and amounts as the screens write them, in English.
 *
 * Money travels as integer millionths of a US dollar (`_micro_usd` in the
 * read API) and stays an integer until it is written here, so that a total
 * is exactly the sum of its parts.
 */

const COUNT = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });
const CENTS = new Intl.NumberFormat("en-US", {
  style: "currency",
  currency: "USD",
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
const DOLLARS = new Intl.NumberFormat("en-US", {
  style: "currency",
  currency: "USD",
  maximumFractionDigits: 0,
});

/** "12,345". */
export function formatCount(count: number): string {
  return COUNT.format(count);
}

/**
 * An amount in millionths of a US dollar as "$0.25". An amount that is not
 * zero never reads "$0.00": below half a cent it is "<$0.01".
 */
export function formatUsd(microUsd: number): string {
  if (microUsd > 0 && microUsd < 5000) {
    return `<${CENTS.format(0.01)}`;
  }
  // Rounded to whole cents on integers: half a cent goes up, whatever the
  // binary fraction of the amount in dollars is.
  return CENTS.format(Math.round(microUsd / 10_000) / 100);
}

/** A round amount without its cents ("$100"), any other as `formatUsd`. */
export function formatUsdShort(microUsd: number): string {
  return microUsd % 1_000_000 === 0
    ? DOLLARS.format(microUsd / 1_000_000)
    : formatUsd(microUsd);
}
