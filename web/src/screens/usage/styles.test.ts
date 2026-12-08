import { describe, expect, it } from "vitest";
import blocks from "./blocks.module.css?raw";
import budget from "./BudgetCard.module.css?raw";
import efficiency from "./EfficiencyCard.module.css?raw";
import kpis from "./KpiCards.module.css?raw";
import donut from "./ModelDonut.module.css?raw";
import calls from "./RecentCalls.module.css?raw";
import table from "./RoundTable.module.css?raw";
import chart from "./TokenChart.module.css?raw";
import page from "./UsagePage.module.css?raw";

// jsdom applies no layout, no media query and paints nothing, so how the
// screen looks cannot be observed here. These checks only pin the values
// ported from design/reference/06-usage.dc.html and the rules of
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

describe("Usage responsive rules (design/DESIGN.md §7)", () => {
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
    expect(rule(page, "  .page", TABLET)).toContain("padding: 44px 48px 64px");
    expect(rule(page, ".content")).toContain("max-width: 1100px");
  });

  it("stack the rows of blocks below 1280 px and lay them out as the mockup from there", () => {
    const rows = rule(page, ".pair,\n.trio");
    expect(rows).toContain("grid-template-columns: minmax(0, 1fr)");
    expect(rows).toContain("gap: 12px");
    expect(rule(page, ".pair > *,\n.trio > *")).toContain("min-width: 0");

    expect(rule(page, "  .pair", DESKTOP)).toContain(
      "grid-template-columns: minmax(0, 1fr) 320px",
    );
    expect(rule(page, "  .trio", DESKTOP)).toContain(
      "grid-template-columns: repeat(3, minmax(0, 1fr))",
    );
  });

  it("fit as many figures per row as 230 px allows", () => {
    const grid = rule(kpis, ".kpis");

    expect(grid).toContain(
      "grid-template-columns: repeat(auto-fit, minmax(230px, 1fr))",
    );
    expect(grid).toContain("gap: 12px");
  });

  it("scroll the table inside its card rather than the page", () => {
    expect(rule(table, ".scroll")).toContain("overflow-x: auto");
    expect(rule(table, ".table")).toContain("min-width: 760px");
    expect(rule(table, ".card")).toContain("overflow: hidden");
  });

  it("set no other fixed width a phone could not hold", () => {
    const widths = Object.entries(screenStylesheets).flatMap(([path, css]) =>
      Array.from(
        css.matchAll(/(?:^|\s)(?:min-)?width:\s*(\d+)px/g),
        (match) => ({ path, width: Number(match[1]) }),
      ),
    );

    for (const { path, width } of widths) {
      if (path.endsWith("RoundTable.module.css") && width === 760) {
        continue;
      }
      expect(width, path).toBeLessThanOrEqual(320);
    }
  });

  it("wrap the header and the donut instead of overflowing", () => {
    expect(rule(page, ".header")).toContain("flex-wrap: wrap");
    expect(rule(donut, ".body")).toContain("flex-wrap: wrap");
    expect(rule(donut, ".legend")).toContain("min-width: 140px");
  });
});

describe("Usage values from the mockup", () => {
  it("title the page and its cards with the metrics of the design", () => {
    expect(rule(page, ".eyebrow")).toContain("font-size: 14px");
    const heading = rule(page, ".heading");
    expect(heading).toContain("font-size: 34px");
    expect(heading).toContain("font-weight: 600");
    expect(heading).toContain("letter-spacing: -0.035em");

    expect(rule(blocks, ".card")).toContain("padding: 20px 22px");
    expect(rule(blocks, ".title")).toContain("font-size: 15px");
    expect(rule(blocks, ".title")).toContain("font-weight: 500");
  });

  it("set the period control as the mockup's segments", () => {
    expect(rule(page, ".header .periods")).toContain("border-radius: 12px");
    const segment = rule(page, ".header .periods > button");
    expect(segment).toContain("padding: 7px 13px");
    expect(segment).toContain("border-radius: 9px");
    expect(segment).toContain("font-size: 13.5px");
  });

  it("write the figures as big numbers with tabular digits", () => {
    const value = rule(kpis, ".value");

    expect(rule(kpis, ".kpi")).toContain("padding: 20px");
    expect(value).toContain("font-size: 32px");
    expect(value).toContain("font-weight: 600");
    expect(value).toContain("letter-spacing: -0.04em");
    expect(rule(kpis, ".bars")).toContain("height: 18px");
    expect(rule(kpis, ".bars")).toContain("gap: 3px");
  });

  it("draw the series in the colors of the sides, Blue's area and line over Red's", () => {
    expect(rule(chart, ".blueArea")).toContain("fill: var(--blS)");
    expect(rule(chart, ".redArea")).toContain("fill: var(--reS)");
    expect(rule(chart, ".blueLine")).toContain("stroke: var(--bl)");
    expect(rule(chart, ".blueLine")).toContain("stroke-width: 2.4");
    expect(rule(chart, ".redLine")).toContain("stroke: var(--re)");
    expect(rule(chart, ".redLine")).toContain("stroke-width: 2");
    expect(rule(chart, ".reveal")).toContain("fill: var(--sf)");
    expect(rule(chart, ".axis")).toContain("font-size: 11.5px");
  });

  it("draw bars as 8 px tracks of --sf2 (design/DESIGN.md §4)", () => {
    for (const [css, selector] of [
      [budget, ".bar"],
      [efficiency, ".track"],
      [table, ".bar"],
    ] as const) {
      const bar = rule(css, selector);
      expect(bar).toContain("height: 8px");
      expect(bar).toContain("background: var(--sf2)");
    }
    expect(rule(budget, ".projected")).toContain("opacity: 0.18");
  });

  it("list the recent calls in 13 px rows under 1 px rules", () => {
    const row = rule(calls, ".call");

    expect(row).toContain("padding: 8px 0");
    expect(row).toContain("border-top: 1px solid var(--bd)");
    expect(row).toContain("font-size: 13px");
    expect(rule(calls, ".dot")).toContain("width: 7px");
  });

  it("write the costs in Geist Mono 12 px: a model's under its share, a call's after its tokens", () => {
    const detail = rule(donut, ".detail");
    expect(detail).toContain("justify-content: space-between");
    expect(detail).toContain("font-size: 12px");
    expect(detail).toContain("padding-left: 16px");
    expect(rule(donut, ".role")).toContain("color: var(--mu)");
    expect(rule(donut, ".cost")).toContain("font-family: var(--font-mono)");

    const cost = rule(calls, ".cost");
    expect(cost).toContain("font-family: var(--font-mono)");
    expect(cost).toContain("font-size: 12px");
    expect(cost).toContain("text-align: right");
    expect(cost).toContain("min-width: 6ch");
  });

  it("set the table in 13.5 px with 12.5 px headers on --sf2", () => {
    expect(rule(table, ".table")).toContain("font-size: 13.5px");
    expect(rule(table, ".table thead tr")).toContain("background: var(--sf2)");
    expect(rule(table, ".table thead tr")).toContain("font-size: 12.5px");
    expect(rule(table, ".table td")).toContain("padding: 11px 10px");
    expect(rule(table, ".volume")).toContain("width: 26%");
  });
});
