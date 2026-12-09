import { describe, expect, it } from "vitest";
import card from "./AgentCard.module.css?raw";
import stats from "./AgentStats.module.css?raw";

// jsdom applies no layout and paints nothing, so how the cards look cannot
// be observed here. These checks only pin the values ported from
// design/reference/03-live.dc.html and the rules of design/DESIGN.md §4 and
// §5; the rendering is a manual browser check.

const TABLET = "@media (min-width: 768px)";

/** Declarations of `selector`, outside any media query or inside `media`. */
function rule(css: string, selector: string, media?: string): string {
  const mediaStart = css.indexOf("@media");
  const scope = media
    ? css.slice(css.indexOf(media))
    : css.slice(0, mediaStart === -1 ? undefined : mediaStart);
  const start = scope.indexOf(`\n${selector} {`);
  return start === -1 ? "" : scope.slice(start, scope.indexOf("}", start));
}

describe("agent card against the mockup", () => {
  it("header: padding 16 x 18 x 12, its two parts 12 px apart", () => {
    const header = rule(card, ".header");

    expect(header).toContain("padding: 16px 18px 12px");
    expect(header).toContain("justify-content: space-between");
    expect(header).toContain("gap: 12px");
  });

  it("icon tile: 36 px, radius 10, tinted with the side", () => {
    const tile = rule(card, ".tile");

    expect(tile).toContain("width: 36px");
    expect(tile).toContain("height: 36px");
    expect(tile).toContain("border-radius: 10px");
    expect(rule(card, ".redTile")).toContain("background: var(--reS)");
    expect(rule(card, ".blueTile")).toContain("background: var(--blS)");
  });

  it("title 15 px / 600 with its role muted at 400", () => {
    expect(rule(card, ".title")).toContain("font-size: 15px");
    expect(rule(card, ".title")).toContain("font-weight: 600");
    expect(rule(card, ".role")).toContain("color: var(--mu)");
    expect(rule(card, ".role")).toContain("font-weight: 400");
  });

  it("state line: 12.5 px muted after a 6 px dot, 6 px apart", () => {
    const state = rule(card, ".state");

    expect(state).toContain("font-size: 12.5px");
    expect(state).toContain("color: var(--mu)");
    expect(state).toContain("gap: 6px");
    expect(rule(card, ".dot")).toContain("width: 6px");
    expect(rule(card, ".dot")).toContain("height: 6px");
    expect(rule(card, ".dot")).toContain("border-radius: 50%");
  });

  it("model: Geist Mono 11.5 px muted, wrapped rather than overflowing", () => {
    const model = rule(card, ".model");

    expect(model).toContain("font-family: var(--font-mono)");
    expect(model).toContain("font-size: 11.5px");
    expect(model).toContain("margin: 4px 0 0");
    expect(model).toContain("overflow-wrap: anywhere");
  });
});

describe("agent numbers against the mockup", () => {
  it("four columns 8 px apart from 768 px, two on phones", () => {
    expect(rule(stats, ".stats")).toContain(
      "grid-template-columns: repeat(2, minmax(0, 1fr))",
    );
    expect(rule(stats, "  .stats", TABLET)).toContain(
      "grid-template-columns: repeat(4, minmax(0, 1fr))",
    );
    expect(rule(stats, ".stats")).toContain("gap: 8px");
    expect(rule(stats, ".stats")).toContain("padding: 12px 18px 16px");
  });

  it("label 11.5 px muted over a Geist Mono 14 px value", () => {
    expect(rule(stats, ".label")).toContain("font-size: 11.5px");
    expect(rule(stats, ".label")).toContain("color: var(--mu)");
    expect(rule(stats, ".value")).toContain("font-family: var(--font-mono)");
    expect(rule(stats, ".value")).toContain("font-size: 14px");
    expect(rule(stats, ".value")).toContain("margin: 3px 0 0");
  });

  it("cost of the round: a row across the columns under a 1 px rule", () => {
    const cost = rule(stats, ".cost");

    expect(cost).toContain("grid-column: 1 / -1");
    expect(cost).toContain("justify-content: space-between");
    expect(cost).toContain("border-top: 1px solid var(--bd)");
    // The metrics of the numbers above: a muted 11.5 px label, and the
    // amount on one line beside it rather than under it.
    expect(rule(stats, ".costLabel")).toContain("font-size: 11.5px");
    expect(rule(stats, ".costLabel")).toContain("color: var(--mu)");
    expect(rule(stats, ".costValue")).toContain("margin: 0");
    expect(rule(stats, ".costValue")).toContain("white-space: nowrap");
    expect(rule(stats, "span.estimate")).toContain("font-size: 11px");
  });
});
