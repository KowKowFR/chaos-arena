import { multiLine } from "../../format/text.ts";

/**
 * The paragraphs of the analysis of a round (`RoundLog.analysis`: plain
 * text, paragraphs separated by a blank line), each made safe to print and
 * trimmed. Blank paragraphs are dropped; a line break inside a paragraph is
 * kept.
 */
export function analysisParagraphs(analysis: string): string[] {
  return multiLine(analysis)
    .split(/\n[ \t]*\n/)
    .map((paragraph) => paragraph.trim())
    .filter((paragraph) => paragraph !== "");
}
