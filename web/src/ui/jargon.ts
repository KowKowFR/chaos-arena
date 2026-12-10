import { messages } from "../i18n/index.ts";

type Entry = { words: readonly string[]; text: string };

const entries: readonly Entry[] = messages.jargon;

/** One pattern for every word, longest first, whole words only. */
export const PATTERN = new RegExp(
  `(?<![\\p{L}\\d])(${entries
    .flatMap((entry) => entry.words)
    .sort((a, b) => b.length - a.length)
    .join("|")})(?![\\p{L}\\d])`,
  "giu",
);

/** The explanation of a jargon word, or `null` when it is not one. */
export function explain(word: string): string | null {
  for (const entry of entries) {
    for (const pattern of entry.words) {
      if (new RegExp(`^(?:${pattern})$`, "iu").test(word)) {
        return entry.text;
      }
    }
  }
  return null;
}
