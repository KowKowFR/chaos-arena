/**
 * Text that comes from the players, made safe to print. Commands are built
 * from arguments chosen by a model, reasoning is written by one, and outputs
 * come from a cluster an adversary has tampered with: all of it is shown as
 * plain text, and nothing in it may hide, reorder or overwrite what is
 * around it.
 */

/**
 * Characters that draw nothing or change how their neighbours are drawn:
 * controls (escape, backspace, carriage return...), format characters
 * (bidirectional overrides, zero-width marks, byte order mark) and the
 * Unicode line and paragraph separators.
 */
const INVISIBLE = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu;

const NAMED: Readonly<Record<string, string>> = {
  "\n": "\\n",
  "\r": "\\r",
  "\t": "\\t",
};

function escaped(char: string): string {
  return NAMED[char] ?? `\\u{${(char.codePointAt(0) ?? 0).toString(16)}}`;
}

/**
 * `text` on one line: every invisible character, line breaks included, is
 * replaced by its escape sequence (`\n`, `\u{1b}`, `\u{202e}`).
 */
export function singleLine(text: string): string {
  return text.replace(INVISIBLE, escaped);
}

/**
 * `text` with its line breaks and tabs kept, and every other invisible
 * character replaced by its escape sequence. Windows and old Mac line ends
 * become `\n`, so a carriage return cannot overwrite the start of a line.
 */
export function multiLine(text: string): string {
  return text
    .replace(/\r\n?/g, "\n")
    .replace(INVISIBLE, (char) =>
      char === "\n" || char === "\t" ? char : escaped(char),
    );
}

/** The first `max` characters of `text`, without cutting a surrogate pair. */
function head(text: string, max: number): string {
  if (text.length <= max) {
    return text;
  }
  const last = text.charCodeAt(max - 1);
  const splitsPair = last >= 0xd800 && last <= 0xdbff;
  return text.slice(0, splitsPair ? max - 1 : max);
}

/** `text` in at most `max` characters, ending with `…` when it was cut. */
export function clip(text: string, max: number): string {
  return text.length <= max ? text : `${head(text, max - 1)}…`;
}

/** Lines of an output shown before it is expanded. */
export const PREVIEW_LINES = 3;
/** Characters of an output shown before it is expanded. */
export const PREVIEW_CHARS = 240;

export type OutputPreview = {
  /** What is shown by default. */
  shown: string;
  /** How many characters of the output are left out of `shown`. */
  hidden: number;
};

/**
 * The start of an output: its first {@link PREVIEW_LINES} lines, in at most
 * {@link PREVIEW_CHARS} characters. `hidden` is 0 when that is all of it.
 */
export function previewOutput(output: string): OutputPreview {
  const lines = output.split("\n", PREVIEW_LINES + 1);
  const firstLines = lines.slice(0, PREVIEW_LINES).join("\n");
  const shown = head(firstLines, PREVIEW_CHARS).trimEnd();
  return { shown, hidden: output.length - shown.length };
}
