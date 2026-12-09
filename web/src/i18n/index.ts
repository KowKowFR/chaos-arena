import { type Messages } from "./en.ts";
import { fr } from "./fr.ts";

export type { Messages };
export { lang, locale } from "./locale.ts";

/**
 * Strings of the active language: French. `en.ts` stays the reference
 * shape, and `fr.ts` is typed against it, so a key added in English and
 * missing in French fails the type check.
 */
export const messages: Messages = fr;
