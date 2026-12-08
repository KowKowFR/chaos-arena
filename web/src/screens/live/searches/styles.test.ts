import { describe, expect, it } from "vitest";
import css from "./BlueSearches.module.css?raw";

// jsdom applies no layout and paints nothing. These checks only pin the
// values ported from design/reference/03-live.dc.html and the rules of
// design/DESIGN.md §4 and §7; the rendering is a manual browser check.

/** Declarations of the rule whose selector is exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  return start === -1 ? "" : css.slice(start, css.indexOf("}", start));
}

describe("Blue's searches against the mockup", () => {
  it("card: padding 18 x 20, title 15 px / 500, caption 12 px muted", () => {
    expect(rule(".card")).toContain("padding: 18px 20px");
    expect(rule(".card")).toContain("flex-direction: column");
    expect(rule(".title")).toContain("font-size: 15px");
    expect(rule(".title")).toContain("font-weight: 500");
    expect(rule(".source")).toContain("font-size: 12px");
    expect(rule(".source")).toContain("color: var(--mu)");
    expect(rule(".dot")).toContain("background: var(--bl)");
  });

  it("terminal: --bg inset, radius 12, Geist Mono 12.5 px, line-height 1.65", () => {
    const log = rule(".log");

    expect(rule(".terminal")).toContain("margin-top: 14px");
    expect(log).toContain("padding: 14px 16px");
    expect(log).toContain("border: 1px solid var(--bd)");
    expect(log).toContain("border-radius: var(--radius-md)");
    expect(log).toContain("background: var(--bg)");
    expect(log).toContain("font-family: var(--font-mono)");
    expect(log).toContain("font-size: 12.5px");
    expect(log).toContain("line-height: 1.65");
  });

  it("terminal: a fixed height it scrolls in, whatever it holds (DESIGN.md §7)", () => {
    expect(rule(".terminal")).toContain("min-height: 250px");
    expect(rule(".terminal")).toContain("position: relative");
    // Out of the flow: what the log holds cannot stretch the card.
    expect(rule(".log")).toContain("position: absolute");
    expect(rule(".log")).toContain("inset: 0");
    expect(rule(".log")).toContain("overflow-y: auto");
  });

  it("line: 10 px between lines and between time, tag and command", () => {
    expect(rule(".entry")).toContain("margin-bottom: 10px");
    expect(rule(".call")).toContain("gap: 10px");
    expect(rule(".call")).toContain("align-items: baseline");
    expect(rule(".time")).toContain("color: var(--mu)");
    expect(rule(".result")).toContain("padding-left: 52px");
    expect(rule(".result")).toContain("color: var(--mu)");
  });

  it("tag: 11 px, padding 1 x 7, radius 5, its color on a 14 % tint", () => {
    const tag = rule(".tag");

    expect(tag).toContain("font-size: 11px");
    expect(tag).toContain("padding: 1px 7px");
    expect(tag).toContain("border-radius: 5px");
    for (const [kind, token] of [
      ["promql", "--am"],
      ["k8s", "--gr"],
      ["logs", "--bl"],
      ["declare", "--re"],
      ["action", "--tx"],
      ["unknown", "--mu"],
    ]) {
      expect(rule(`.${kind}`)).toContain(`color: var(${token})`);
      expect(rule(`.${kind}`)).toContain(
        `background: color-mix(in srgb, var(${token}) 14%, transparent)`,
      );
    }
  });

  it("result: red for an error and a wrong diagnosis, green for a correct one", () => {
    expect(rule(".error,\n.wrong")).toContain("color: var(--re)");
    expect(rule(".correct")).toContain("color: var(--gr)");
    expect(rule(".partial")).toContain("color: var(--am)");
  });

  it("caret: a 7 x 14 px block (DESIGN.md §4)", () => {
    expect(rule(".caret")).toContain("width: 7px");
    expect(rule(".caret")).toContain("height: 14px");
  });

  it("long text wraps instead of widening the block", () => {
    expect(rule(".log")).toContain("overflow-x: hidden");
    expect(rule(".command")).toContain("overflow-wrap: anywhere");
    expect(rule(".command")).toContain("min-width: 0");
    expect(rule(".body")).toContain("min-width: 0");
    expect(rule(".output")).toContain("overflow-wrap: anywhere");
    expect(rule(".output")).toContain("white-space: pre-wrap");
  });

  it("has no breakpoint of its own", () => {
    expect(css).not.toContain("@media");
  });
});
