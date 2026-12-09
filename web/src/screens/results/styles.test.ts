import { describe, expect, it } from "vitest";
import bars from "./FaultBars.module.css?raw";
import table from "./FaultTable.module.css?raw";
import kpis from "./KpiCards.module.css?raw";
import tabs from "./MatchupTabs.module.css?raw";
import page from "./ResultsPage.module.css?raw";
import takeaways from "./Takeaways.module.css?raw";

// jsdom applies no layout, no media query and paints nothing, so how the
// screen looks cannot be observed here. These checks only pin the values
// ported from design/reference/04-results.dc.html and the rules of
// design/DESIGN.md §5 and §7; the rendering is a manual browser check.

const screenStylesheets = import.meta.glob<string>("./*.css", {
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

describe("Results responsive rules (design/DESIGN.md §7)", () => {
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
    expect(rule(page, ".content")).toContain("max-width: 1040px");
  });

  it("stack the bars and the takeaways below 1280 px, as the mockup from there", () => {
    expect(rule(page, ".row")).toContain("flex-direction: column");
    expect(rule(page, "  .row", DESKTOP)).toContain("flex-direction: row");
    expect(rule(page, "  .bars", DESKTOP)).toContain("flex: 1.4 1 440px");
    expect(rule(page, "  .takeaways", DESKTOP)).toContain("flex: 1 1 300px");
  });

  it("put the kind of fault above its bars on phones, at their left from 768 px", () => {
    expect(rule(bars, ".row")).toContain(
      "grid-template-columns: minmax(0, 1fr) 44px",
    );
    expect(rule(bars, "  .row", TABLET)).toContain(
      "grid-template-columns: 140px minmax(0, 1fr) 44px",
    );
  });

  it("scroll the table inside its card rather than widen the page", () => {
    expect(rule(table, ".scroll")).toContain("overflow-x: auto");
    expect(rule(table, ".table")).toContain("min-width: 720px");
    expect(rule(kpis, ".grid")).toContain(
      "grid-template-columns: repeat(auto-fit, minmax(220px, 1fr))",
    );
  });

  it("set no other fixed width a phone could not hold", () => {
    const widths = Object.entries(screenStylesheets).flatMap(([path, css]) =>
      Array.from(
        css.matchAll(/(?:^|\s)(?:min-)?width:\s*(\d+)px/g),
        (match) => [path, Number(match[1])] as const,
      ),
    );

    for (const [path, width] of widths) {
      if (path === "./FaultTable.module.css" && width === 720) {
        continue;
      }
      if (path === "./RoundsTable.module.css" && width === 860) {
        continue;
      }
      expect(width, path).toBeLessThanOrEqual(320);
    }
  });
});

describe("Results metrics (design/reference/04-results.dc.html)", () => {
  it("title the page at 36 px / 600 / -0.035em", () => {
    const title = rule(page, ".title");

    expect(title).toContain("font-size: 36px");
    expect(title).toContain("font-weight: 600");
    expect(title).toContain("letter-spacing: -0.035em");
  });

  it("draw the tabs as the segmented control of the mockup", () => {
    const track = rule(tabs, ".tablist");
    const tab = rule(tabs, ".tab");
    const active = rule(tabs, '.tab[aria-selected="true"]');

    expect(track).toContain("padding: 4px");
    expect(track).toContain("border-radius: 12px");
    expect(track).toContain("background: var(--sf2)");
    expect(tab).toContain("padding: 8px 14px");
    expect(tab).toContain("border-radius: 9px");
    expect(tab).toContain("font-size: 14px");
    expect(active).toContain("background: var(--sf)");
    expect(active).toContain("box-shadow: 0 1px 3px #0000001f");
  });

  it("size the KPI cards and their value", () => {
    expect(rule(kpis, ".card")).toContain("border-radius: 16px");
    expect(rule(kpis, ".card")).toContain("padding: 18px 20px");
    expect(rule(kpis, ".value")).toContain("font-size: 22px");
  });

  it("draw 8 px bars, blue for series A and muted for series B", () => {
    expect(rule(bars, ".track")).toContain("height: 8px");
    expect(rule(bars, ".track")).toContain("background: var(--sf2)");
    expect(rule(bars, ".a")).toContain("background: var(--bl)");
    expect(rule(bars, ".b")).toContain("background: var(--mu)");
    expect(rule(bars, ".b")).toContain("opacity: 0.45");
  });

  it("ease the width of a bar over .9 s (design/DESIGN.md §5)", () => {
    expect(rule(bars, ".fill")).toContain(
      "transition: width 0.9s var(--ease-out)",
    );
  });

  it("tint the advantage pill of the side ahead, mute the others", () => {
    expect(rule(table, ".pill")).toContain("padding: 4px 10px");
    expect(rule(table, ".pill")).toContain("font-size: 12.5px");
    expect(rule(table, ".blue")).toContain("background: var(--blS)");
    expect(rule(table, ".red")).toContain("background: var(--reS)");
    expect(rule(table, ".neutral")).toContain("background: var(--sf2)");
  });

  it("make the replay a primary button", () => {
    const replay = rule(takeaways, ".replay");

    expect(replay).toContain("background: var(--tx)");
    expect(replay).toContain("color: var(--bg)");
    expect(replay).toContain("border-radius: 12px");
  });
});
