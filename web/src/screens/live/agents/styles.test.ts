import { describe, expect, it } from "vitest";
import card from "./AgentCard.module.css?raw";
import stats from "./AgentStats.module.css?raw";
import terminal from "./ReasoningTerminal.module.css?raw";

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

describe("reasoning terminal against the mockup and DESIGN.md §4", () => {
  it("is an inset of fixed height: --sf2, radius 12, 132 px", () => {
    const inset = rule(terminal, ".terminal");

    expect(inset).toContain("background: var(--sf2)");
    expect(inset).toContain("border-radius: var(--radius-md)");
    expect(inset).toContain("height: 132px");
    expect(inset).toContain("box-sizing: border-box");
    expect(inset).toContain("margin: 0 12px");
    expect(inset).toContain("padding: 12px 14px");
  });

  it("writes in Geist Mono 12.5 px, line-height 1.7", () => {
    const inset = rule(terminal, ".terminal");

    expect(inset).toContain("font-family: var(--font-mono)");
    expect(inset).toContain("font-size: 12.5px");
    expect(inset).toContain("line-height: 1.7");
  });

  it("scrolls its lines and always keeps room for one", () => {
    const scroller = rule(terminal, ".scroller");

    expect(scroller).toContain("overflow-y: auto");
    expect(scroller).toContain("flex: 1 0 1.7em");
    expect(scroller).toContain("position: relative");
  });

  it("mutes the earlier lines on one row and wraps the current one anywhere", () => {
    const past = rule(terminal, ".past");
    const current = rule(terminal, ".current");

    expect(past).toContain("color: var(--mu)");
    expect(past).toContain("text-overflow: ellipsis");
    expect(past).toContain("white-space: pre");
    expect(current).toContain("color: var(--tx)");
    expect(current).toContain("white-space: pre-wrap");
    expect(current).toContain("overflow-wrap: anywhere");
  });

  it("caret: a 7 x 14 px block in the color of the side", () => {
    const caret = rule(terminal, ".caret");

    expect(caret).toContain("width: 7px");
    expect(caret).toContain("height: 14px");
    expect(caret).toContain("vertical-align: -2px");
    expect(rule(terminal, ".redCaret")).toContain("background: var(--re)");
    expect(rule(terminal, ".blueCaret")).toContain("background: var(--bl)");
  });

  it("masks Red's reasoning in the muted color of its masked attack", () => {
    expect(rule(terminal, ".masked")).toContain("color: var(--mu)");
    expect(rule(terminal, ".facts")).toContain("color: var(--mu)");
  });

  it("reveals the attack from blur(7px) and opacity .6 over 0.6 s (§5)", () => {
    expect(rule(terminal, ".revealed")).toContain("0.6s ease");
    expect(terminal).toMatch(
      /from \{\s*filter: blur\(7px\);\s*opacity: 0\.6;\s*\}/,
    );
    expect(terminal).toMatch(/to \{\s*filter: none;\s*opacity: 1;\s*\}/);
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
