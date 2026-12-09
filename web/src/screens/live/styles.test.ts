import { describe, expect, it } from "vitest";
import page from "./LivePage.module.css?raw";
import clockCss from "./header/RoundClock.module.css?raw";
import header from "./header/LiveHeader.module.css?raw";
import timeline from "./header/PhaseTimeline.module.css?raw";
import strip from "./rounds/RoundsStrip.module.css?raw";
import score from "./scoreboard/SideScore.module.css?raw";

// jsdom applies no layout, no media query and paints nothing, so how the
// screen looks cannot be observed here. These checks only pin the values
// ported from design/reference/03-live.dc.html and the rules of
// design/DESIGN.md §5 and §7; the rendering is a manual browser check.

// Every stylesheet of the screen, the blocks built later included.
const screenStylesheets = import.meta.glob<string>("./**/*.css", {
  query: "?raw",
  import: "default",
  eager: true,
});

const TABLET = "@media (min-width: 768px)";
const DESKTOP = "@media (min-width: 1280px)";

/** Declarations of `selector`, outside any media query or inside `media`. */
function rule(css: string, selector: string, media?: string): string {
  const mediaStart = css.indexOf("@media");
  const scope = media
    ? css.slice(css.indexOf(media))
    : css.slice(0, mediaStart === -1 ? undefined : mediaStart);
  const start = scope.indexOf(`\n${selector} {`);
  return start === -1 ? "" : scope.slice(start, scope.indexOf("}", start));
}

describe("Live responsive rules (design/DESIGN.md §7)", () => {
  it("change layout at the breakpoints of the shell only: 768 px and 1280 px", () => {
    const queries = Object.values(screenStylesheets).flatMap((css) =>
      Array.from(css.matchAll(/@media[^{]*width[^{]*/g), (match) =>
        match[0].trim(),
      ),
    );

    expect(new Set(queries)).toEqual(new Set([TABLET, DESKTOP]));
  });

  it("pad the page by 24 px on phones and as the mockup from 768 px", () => {
    expect(rule(page, ".page")).toContain("padding: 24px");
    expect(rule(page, "  .page", TABLET)).toContain("padding: 40px 48px 64px");
    expect(rule(page, ".page")).toContain("gap: 16px");
  });

  it("stack the two-block rows below 1280 px", () => {
    const rows = rule(page, ".pair,\n.split");

    expect(rows).toContain("grid-template-columns: minmax(0, 1fr)");
    expect(rows).toContain("gap: 16px");
  });

  it("pair the agent cards and set a 380 px side block from 1280 px", () => {
    expect(rule(page, "  .pair", DESKTOP)).toContain(
      "grid-template-columns: repeat(2, minmax(0, 1fr))",
    );
    expect(rule(page, "  .split", DESKTOP)).toContain(
      "grid-template-columns: minmax(0, 1fr) 380px",
    );
  });

  it("let a block shrink below its content, so wide content never widens the page", () => {
    expect(rule(page, ".pair > *,\n.split > *")).toContain("min-width: 0");
  });

  it("wrap the header and the rounds strip instead of overflowing", () => {
    expect(rule(header, ".header")).toContain("flex-wrap: wrap");
    expect(rule(header, ".timeline")).toContain("min-width: 0");
    expect(rule(strip, ".strip")).toContain("flex-wrap: wrap");
    expect(rule(strip, ".cells")).toContain("min-width: 0");
  });

  it("set no fixed width a phone could not hold", () => {
    const widths = Object.values(screenStylesheets).flatMap((css) =>
      Array.from(css.matchAll(/(?:^|\s)(?:min-)?width:\s*(\d+)px/g), (match) =>
        Number(match[1]),
      ),
    );

    for (const width of widths) {
      expect(width).toBeLessThanOrEqual(320);
    }
  });
});

describe("Live header against the mockup", () => {
  it("lays out status, timeline and clock on one wrapping row, 18 px apart", () => {
    const row = rule(header, ".header");

    expect(row).toContain("justify-content: space-between");
    expect(row).toContain("align-items: flex-end");
    expect(row).toContain("gap: 18px");
    expect(rule(header, ".timeline")).toContain("flex: 1 1 420px");
    expect(rule(header, ".timeline")).toContain("max-width: 560px");
  });

  it("round title: 30 px / 600 / -0.035em", () => {
    const title = rule(header, ".round");

    expect(title).toContain("font-size: 30px");
    expect(title).toContain("font-weight: 600");
    expect(title).toContain("letter-spacing: -0.035em");
  });

  it("clock: Geist Mono 32 px / 500 / -0.02em, caption 12.5 px muted", () => {
    const time = rule(clockCss, ".time");

    expect(time).toContain("font-family: var(--font-mono)");
    expect(time).toContain("font-size: 32px");
    expect(time).toContain("font-weight: 500");
    expect(time).toContain("letter-spacing: -0.02em");
    expect(rule(clockCss, ".caption")).toContain("font-size: 12.5px");
    expect(rule(clockCss, ".caption")).toContain("color: var(--mu)");
  });

  it("timeline: six columns 4 px apart, 4 px tracks", () => {
    expect(rule(timeline, ".timeline")).toContain(
      "grid-template-columns: repeat(6, minmax(0, 1fr))",
    );
    expect(rule(timeline, ".timeline")).toContain("gap: 4px");
    expect(rule(timeline, ".track")).toContain("height: 4px");
    expect(rule(timeline, ".track")).toContain("background: var(--sf2)");
  });

  it("timeline: the fill animates its width over 0.5 s, ease-out (DESIGN.md §5)", () => {
    const fill = rule(timeline, ".fill");

    expect(fill).toContain("width 0.5s var(--ease-out)");
    expect(fill).toContain("width: 0");
    expect(rule(timeline, ".done .fill")).toContain("width: 100%");
    expect(rule(timeline, ".current .fill")).toContain("width: 55%");
  });

  it("timeline: the current segment differs by weight, not by color alone", () => {
    expect(rule(timeline, ".current .label")).toContain("font-weight: 500");
    expect(rule(timeline, ".skipped .label")).toContain(
      "text-decoration: line-through",
    );
  });
});

describe("Scoreboard and rounds strip against the mockup", () => {
  it("big score: 30 px / 600 / -0.04em", () => {
    const big = rule(score, ".score");

    expect(big).toContain("font-size: 30px");
    expect(big).toContain("font-weight: 600");
    expect(big).toContain("letter-spacing: -0.04em");
    expect(big).toContain("line-height: 1");
  });

  it("strip: 22 px cells, radius 5, 4 px apart, twenty columns by default", () => {
    expect(rule(strip, ".cell")).toContain("height: 22px");
    expect(rule(strip, ".cell")).toContain("border-radius: 5px");
    expect(rule(strip, ".cells")).toContain("gap: 4px");
    expect(rule(strip, ".cells")).toContain(
      "repeat(var(--strip-columns, 20), minmax(0, 1fr))",
    );
  });

  it("strip: cells take the color of the winner, the round in flight the text color", () => {
    expect(rule(strip, ".red")).toContain("background: var(--re)");
    expect(rule(strip, ".blue")).toContain("background: var(--bl)");
    expect(rule(strip, ".playing")).toContain("background: var(--tx)");
    expect(rule(strip, ".upcoming")).toContain("background: var(--sf2)");
  });

  it("answer sheet: blur(7px) and opacity .6 lifting over 0.6 s (DESIGN.md §5)", () => {
    expect(rule(strip, ".masked")).toContain("filter: blur(7px)");
    expect(rule(strip, ".masked")).toContain("opacity: 0.6");
    expect(rule(strip, ".chip")).toContain("filter 0.6s ease");
    expect(rule(strip, ".chip")).toContain("opacity 0.6s ease");
  });
});
