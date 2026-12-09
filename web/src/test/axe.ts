/**
 * The automated accessibility check of the screens: axe-core, through
 * jest-axe, on what a test rendered.
 *
 * jsdom computes no colors and lays nothing out, so jest-axe turns off the
 * color rules: contrast is checked on the tokens, in
 * src/styles/contrast.test.ts. Everything else axe checks for WCAG 2.1 A
 * and AA runs: names, roles, landmarks, headings, lists, ARIA attributes,
 * labels, duplicate ids...
 */
import type { Result } from "axe-core";
import { configureAxe } from "jest-axe";

const axe = configureAxe({
  runOnly: {
    type: "tag",
    values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "best-practice"],
  },
  rules: {
    // A test renders one screen in a bare document: the page title and
    // the `lang` of <html> belong to index.html, checked on its own.
    "document-title": { enabled: false },
    "html-has-lang": { enabled: false },
  },
});

/** One line per violation: the rule, its impact and where it is. */
function describe(violation: Result): string {
  const where = violation.nodes
    .slice(0, 3)
    .map(
      (node) =>
        `    ${node.target.join(" ")}\n      ${node.failureSummary ?? ""}`,
    )
    .join("\n");
  return `${violation.id} (${violation.impact ?? "?"}): ${violation.help}\n${where}`;
}

/**
 * What axe finds wrong in the document, as readable lines: `[]` when
 * nothing. Compare with `toEqual([])`, so a failure says what and where.
 */
export async function accessibilityViolations(
  root: Element = document.body,
): Promise<string[]> {
  const results = await axe(root);
  return results.violations.map(describe);
}
