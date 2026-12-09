/**
 * The language of the UI: `lang` goes on <html>, `locale` formats every
 * date, time and number (src/ui/format.ts and the screens' own format
 * modules). Money stays in US dollars whatever the locale.
 */
export const lang = "fr";
export const locale = "fr-FR";

/**
 * "1" and "2+" forms of a French word: in French, zero and one take the
 * singular ("0 manche", "1 manche", "2 manches").
 */
export function plural(count: number, one: string, many: string): string {
  return Math.abs(count) < 2 ? one : many;
}
