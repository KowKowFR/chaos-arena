import { Fragment, type ReactNode } from "react";
import { messages } from "../i18n/index.ts";
import styles from "./Jargon.module.css";

type Entry = { words: readonly string[]; text: string };

const entries: readonly Entry[] = messages.jargon;

/** One pattern for every word, longest first, whole words only. */
const PATTERN = new RegExp(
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

/**
 * Plain text with every jargon word (pod, p95, gateway...) explained on
 * hover, and on tap or keyboard focus. The first time a word comes up in
 * the text only, so a sentence is not dotted all over.
 */
export function Jargon({ text }: { text: string }): ReactNode {
  const parts: ReactNode[] = [];
  const seen = new Set<string>();
  let last = 0;
  for (const match of text.matchAll(PATTERN)) {
    const word = match[0];
    const tip = explain(word);
    const index = match.index;
    if (tip === null || seen.has(tip)) {
      continue;
    }
    seen.add(tip);
    parts.push(text.slice(last, index));
    parts.push(
      <span
        key={index}
        className={styles.term}
        tabIndex={0}
        data-tip={tip}
        aria-label={`${word} (${tip})`}
      >
        {word}
      </span>,
    );
    last = index + word.length;
  }
  parts.push(text.slice(last));
  return parts.map((part, index) => <Fragment key={index}>{part}</Fragment>);
}
