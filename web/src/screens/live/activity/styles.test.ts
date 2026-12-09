import { describe, expect, it } from "vitest";
import css from "./Activity.module.css?raw";

// jsdom applies no layout and paints nothing. These checks only pin the
// rules of design/DESIGN.md §4, §5 and §7 the timeline follows; the
// rendering is a manual browser check.

const DESKTOP = "@media (min-width: 1280px)";

/** Declarations of `selector`, outside any media query or inside `media`. */
function rule(selector: string, media?: string): string {
  const mediaStart = css.indexOf("@media");
  const scope = media
    ? css.slice(css.indexOf(media))
    : css.slice(0, mediaStart === -1 ? undefined : mediaStart);
  const start = scope.indexOf(`\n${selector} {`);
  return start === -1 ? "" : scope.slice(start, scope.indexOf("}", start));
}

describe("activity timeline against DESIGN.md", () => {
  it("is an inset of fixed height it scrolls in, whatever it holds", () => {
    expect(rule(".frame")).toContain("height: 420px");
    expect(rule("  .frame", DESKTOP)).toContain("height: 520px");
    expect(rule(".frame")).toContain("position: relative");
    const log = rule(".log");
    expect(log).toContain("position: absolute");
    expect(log).toContain("inset: 0");
    expect(log).toContain("overflow-y: auto");
    expect(log).toContain("overflow-x: hidden");
    expect(log).toContain("background: var(--bg)");
    expect(log).toContain("border-radius: var(--radius-md)");
  });

  it("puts each step on a rail in the color of its side", () => {
    expect(rule(".step")).toContain("border-left-width: 3px");
    expect(rule(".redStep")).toContain("border-left-color: var(--re)");
    expect(rule(".blueStep")).toContain("border-left-color: var(--bl)");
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

  it("verdicts: green allowed, red refused or failed, amber partial", () => {
    expect(rule(".allowed")).toContain("color: var(--gr)");
    expect(rule(".refused")).toContain("color: var(--re)");
    expect(rule(".partial")).toContain("color: var(--am)");
    expect(rule(".neutral")).toContain("color: var(--mu)");
  });

  it("writes commands and outputs in Geist Mono, reasons in the body font", () => {
    expect(rule(".commandLine")).toContain("font-family: var(--font-mono)");
    expect(rule(".result")).toContain("font-family: var(--font-mono)");
    expect(rule(".reason")).not.toContain("font-family");
  });

  it("caret: a 7 x 14 px block (DESIGN.md §4)", () => {
    expect(rule(".caret")).toContain("width: 7px");
    expect(rule(".caret")).toContain("height: 14px");
  });

  it("reveals Red's secrets from blur(7px) and opacity .6 (§5)", () => {
    expect(rule(".revealed")).toContain("animation: blur-reveal 0.6s");
    expect(css).toMatch(/from \{\s*opacity: 0\.6;\s*filter: blur\(7px\);/);
  });

  it("long text wraps instead of widening the card", () => {
    expect(rule(".command")).toContain("overflow-wrap: anywhere");
    expect(rule(".command")).toContain("min-width: 0");
    expect(rule(".output")).toContain("overflow-wrap: anywhere");
    expect(rule(".output")).toContain("white-space: pre-wrap");
    expect(rule(".reasonText")).toContain("overflow-wrap: anywhere");
  });
});
