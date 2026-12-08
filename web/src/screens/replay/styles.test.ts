import { describe, expect, it } from "vitest";
import pageCss from "./ReplayPage.module.css?raw";
import playerCss from "./Player.module.css?raw";
import roundCss from "./RoundReplay.module.css?raw";
import sideCss from "./SideCards.module.css?raw";
import stepCss from "./StepCard.module.css?raw";

// jsdom applies no layout and paints nothing. These checks only pin the
// values ported from design/reference/05-replay.dc.html and the rules of
// design/DESIGN.md §4, §5 and §7; the rendering is a manual browser check.

/**
 * Declarations of the rule whose selector is exactly `selector` in `css`,
 * not a list of selectors that ends with it.
 */
function rule(css: string, selector: string): string {
  let start = css.indexOf(`\n${selector} {`);
  while (start > 0 && css[start - 1] === ",") {
    start = css.indexOf(`\n${selector} {`, start + 1);
  }
  return start === -1 ? "" : css.slice(start, css.indexOf("}", start));
}

/** The rules inside the media query `query` of `css`. */
function media(css: string, query: string): string {
  const start = css.indexOf(`@media ${query} {`);
  return start === -1 ? "" : css.slice(start);
}

describe("Replay page against the mockup", () => {
  it("page: 48 x 56 padding from 768 px, 24 px below, 1040 px wide", () => {
    expect(rule(pageCss, ".page")).toContain("padding: 24px");
    expect(media(pageCss, "(min-width: 768px)")).toContain(
      "padding: 48px 56px 64px",
    );
    expect(rule(pageCss, ".content")).toContain("max-width: 1040px");
  });

  it("back link: 14 px muted, chevron 6 px away", () => {
    const back = rule(pageCss, ".back");

    expect(back).toContain("display: inline-flex");
    expect(back).toContain("gap: 6px");
    expect(back).toContain("font-size: 14px");
    expect(back).toContain("color: var(--mu)");
    expect(back).toContain("text-decoration: none");
  });

  it("header: eyebrow 14 px muted, title 36 px / 600 / -0.035em, 14 px under the link", () => {
    expect(rule(roundCss, ".eyebrow")).toContain("font-size: 14px");
    expect(rule(roundCss, ".eyebrow")).toContain("color: var(--mu)");
    for (const heading of [
      rule(roundCss, ".heading"),
      rule(pageCss, ".title"),
    ]) {
      expect(heading).toContain("font-size: 36px");
      expect(heading).toContain("font-weight: 600");
      expect(heading).toContain("letter-spacing: -0.035em");
    }
    expect(rule(roundCss, ".heading")).toContain("margin: 6px 0 0");
    expect(rule(pageCss, ".round")).toContain("margin-top: 14px");
    expect(rule(roundCss, ".header")).toContain("align-items: flex-end");
    expect(rule(roundCss, ".header")).toContain("gap: 16px");
  });

  it("header pills: 13 px, padding 5 x 11, the winner at 500 on its side's tint", () => {
    expect(rule(roundCss, ".pill")).toContain("padding: 5px 11px");
    expect(rule(roundCss, ".pill")).toContain("border-radius: 999px");
    expect(rule(roundCss, ".pill")).toContain("font-size: 13px");
    expect(rule(roundCss, ".pills")).toContain("gap: 8px");
    expect(rule(roundCss, ".winner")).toContain("font-weight: 500");
    expect(rule(roundCss, ".red")).toContain("background: var(--reS)");
    expect(rule(roundCss, ".red")).toContain("color: var(--re)");
    expect(rule(roundCss, ".blue")).toContain("background: var(--blS)");
    expect(rule(roundCss, ".neutral")).toContain("background: var(--sf2)");
    expect(rule(roundCss, ".neutral")).toContain("color: var(--mu)");
  });

  it("player card: 28 px under the header, padding 18 x 20", () => {
    expect(rule(roundCss, ".player")).toContain("margin-top: 28px");
    expect(rule(playerCss, ".card")).toContain("padding: 18px 20px");
    expect(rule(playerCss, ".controls")).toContain("gap: 10px");
  });

  it("buttons: 40 px previous and next, radius 10; a 48 px disc to play", () => {
    const step = rule(playerCss, ".stepButton");
    const play = rule(playerCss, ".play");

    expect(step).toContain("width: 40px");
    expect(step).toContain("height: 40px");
    expect(step).toContain("border: 1px solid var(--bd)");
    expect(step).toContain("border-radius: 10px");
    expect(step).toContain("background: var(--sf)");
    expect(play).toContain("width: 48px");
    expect(play).toContain("height: 48px");
    expect(play).toContain("border-radius: 50%");
    expect(play).toContain("background: var(--tx)");
    expect(play).toContain("color: var(--bg)");
    expect(rule(playerCss, ".stepButton:hover,\n.play:hover")).toContain(
      "transform: translateY(-1px)",
    );
  });

  it("counter and clock: 14 px, the clock in Geist Mono at the end of the line", () => {
    expect(rule(playerCss, ".counter")).toContain("margin-left: 6px");
    expect(rule(playerCss, ".counter")).toContain("color: var(--mu)");
    expect(rule(playerCss, ".position")).toContain("color: var(--tx)");
    expect(rule(playerCss, ".position")).toContain("font-weight: 500");
    expect(rule(playerCss, ".clock")).toContain("margin-left: auto");
    expect(rule(playerCss, ".clock")).toContain(
      "font-family: var(--font-mono)",
    );
    expect(rule(playerCss, ".clock")).toContain("font-size: 14px");
  });

  it("progress bar: 6 px track 16 px under, the fill moving in .6 s ease-out", () => {
    expect(rule(playerCss, ".track")).toContain("height: 6px");
    expect(rule(playerCss, ".track")).toContain("margin-top: 16px");
    expect(rule(playerCss, ".track")).toContain("background: var(--sf2)");
    expect(rule(playerCss, ".fill")).toContain("background: var(--tx)");
    expect(rule(playerCss, ".fill")).toContain(
      "transition: width 0.6s var(--ease-out)",
    );
  });

  it("step pills: 36 px, radius 9, Geist Mono 12 px, 6 px apart, colored by actor", () => {
    const pill = rule(playerCss, ".pill");

    expect(rule(playerCss, ".pills")).toContain("gap: 6px");
    expect(rule(playerCss, ".pills")).toContain("margin: 12px 0 0");
    expect(pill).toContain("height: 36px");
    expect(pill).toContain("border-radius: 9px");
    expect(pill).toContain("font-family: var(--font-mono)");
    expect(pill).toContain("font-size: 12px");
    expect(pill).toContain("border: 1px solid var(--bd)");
    expect(pill).toContain("color: var(--mu)");
    expect(pill).toContain("transition: all 0.3s ease");
    expect(rule(playerCss, ".reached")).toContain("color: var(--tx)");
    for (const [actor, token] of [
      ["red", "--re"],
      ["blue", "--bl"],
      ["referee", "--am"],
    ]) {
      const current = rule(playerCss, `.current.${actor}`);
      expect(current).toContain(`border-color: var(${token})`);
      expect(current).toContain(
        `background: color-mix(in srgb, var(${token}) 14%, transparent)`,
      );
    }
  });

  it("step card: padding 24 x 26, title 22 px / 600, reasoning 16 px / 1.6 muted", () => {
    expect(rule(stepCss, ".card")).toContain("padding: 24px 26px");
    expect(rule(stepCss, ".actor")).toContain("font-size: 14px");
    expect(rule(stepCss, ".actor")).toContain("font-weight: 500");
    expect(rule(stepCss, ".chip")).toContain("width: 8px");
    expect(rule(stepCss, ".chip")).toContain("border-radius: 3px");
    expect(rule(stepCss, ".referee")).toContain("background: var(--am)");
    expect(rule(stepCss, ".title")).toContain("margin: 14px 0 0");
    expect(rule(stepCss, ".title")).toContain("font-size: 22px");
    expect(rule(stepCss, ".title")).toContain("letter-spacing: -0.02em");
    const statement = rule(stepCss, ".statement");
    expect(statement).toContain("margin: 10px 0 0");
    expect(statement).toContain("font-size: 16px");
    expect(statement).toContain("line-height: 1.6");
    expect(statement).toContain("color: var(--mu)");
  });

  it("verdict pill: 12.5 px / 500, padding 4 x 10, green or red on a 14 % tint", () => {
    const verdict = rule(stepCss, ".verdict");

    expect(verdict).toContain("font-size: 12.5px");
    expect(verdict).toContain("font-weight: 500");
    expect(verdict).toContain("padding: 4px 10px");
    expect(rule(stepCss, ".good")).toContain(
      "background: color-mix(in srgb, var(--gr) 14%, transparent)",
    );
    expect(rule(stepCss, ".bad")).toContain("color: var(--re)");
  });

  it("code panel: radius 12, header 12 px on --sf2, call in blue, result muted", () => {
    expect(rule(stepCss, ".panel")).toContain("margin-top: 20px");
    expect(rule(stepCss, ".panel")).toContain(
      "border-radius: var(--radius-md)",
    );
    expect(rule(stepCss, ".panelHeader")).toContain("padding: 9px 14px");
    expect(rule(stepCss, ".panelHeader")).toContain("background: var(--sf2)");
    expect(rule(stepCss, ".panelHeader")).toContain("font-size: 12px");
    const blocks = rule(stepCss, ".call,\n.result");
    expect(blocks).toContain("padding: 14px");
    expect(blocks).toContain("font-family: var(--font-mono)");
    expect(blocks).toContain("font-size: 13.5px");
    expect(blocks).toContain("white-space: pre-wrap");
    expect(rule(stepCss, ".call")).toContain("color: var(--bl)");
    expect(rule(stepCss, ".call")).toContain(
      "border-bottom: 1px solid var(--bd)",
    );
    expect(rule(stepCss, ".result")).toContain("color: var(--mu)");
  });

  it("side cards: padding 20 x 22, title 15 px / 500, bars of 6 px moving in .6 s", () => {
    expect(rule(sideCss, ".card")).toContain("padding: 20px 22px");
    expect(rule(sideCss, ".title")).toContain("font-size: 15px");
    expect(rule(sideCss, ".title")).toContain("font-weight: 500");
    expect(rule(sideCss, ".points")).toContain("gap: 14px");
    expect(rule(sideCss, ".points")).toContain("margin: 16px 0 0");
    expect(rule(sideCss, ".row")).toContain("font-size: 13.5px");
    expect(rule(sideCss, ".value")).toContain("font-family: var(--font-mono)");
    expect(rule(sideCss, ".track")).toContain("margin-top: 7px");
    expect(rule(sideCss, ".track")).toContain("height: 6px");
    expect(rule(sideCss, ".fill")).toContain(
      "transition: width 0.6s var(--ease-out)",
    );
    expect(rule(sideCss, ".bulb")).toContain("color: var(--gr)");
    expect(rule(sideCss, ".paragraph")).toContain("font-size: 14.5px");
    expect(rule(sideCss, ".paragraph")).toContain("line-height: 1.6");
    expect(rule(sideCss, ".fix")).toContain("color: var(--tx)");
  });

  it("puts the side cards next to the step card from 1280 px, under it below", () => {
    expect(rule(roundCss, ".row")).toContain(
      "grid-template-columns: minmax(0, 1fr)",
    );
    expect(rule(roundCss, ".row")).toContain("gap: 14px");
    expect(rule(roundCss, ".row")).toContain("margin-top: 14px");
    expect(media(roundCss, "(min-width: 1280px)")).toContain(
      "grid-template-columns: minmax(0, 1fr) 300px",
    );
  });

  it("wraps long text instead of widening the page", () => {
    expect(rule(stepCss, ".title")).toContain("overflow-wrap: anywhere");
    expect(rule(stepCss, ".statement")).toContain("overflow-wrap: anywhere");
    expect(rule(stepCss, ".call,\n.result")).toContain(
      "overflow-wrap: anywhere",
    );
    expect(rule(sideCss, ".paragraph")).toContain("overflow-wrap: anywhere");
  });

  it("animates only what the mockup does, which reduced motion stops", () => {
    // design/tokens.css turns every animation and transition off under
    // prefers-reduced-motion; nothing here turns one back on.
    for (const css of [pageCss, playerCss, roundCss, sideCss, stepCss]) {
      expect(css).not.toContain("!important");
      expect(css).not.toContain("prefers-reduced-motion");
      expect(css).not.toContain("@keyframes");
    }
  });
});
