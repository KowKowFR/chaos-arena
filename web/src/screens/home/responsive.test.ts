import { describe, expect, it } from "vitest";

// jsdom applies no layout and no media query, so the responsive behavior of
// design/DESIGN.md §7 cannot be observed here. These checks only guard the
// rules it relies on; how the page looks at each width is a manual browser
// check.

const stylesheets = import.meta.glob<string>("./*.css", {
  query: "?raw",
  import: "default",
  eager: true,
});

const TABLET = "@media (min-width: 768px)";
const DESKTOP = "@media (min-width: 1280px)";
const REDUCED_MOTION = "@media (prefers-reduced-motion: reduce)";

/** Declarations of `selector`, outside any media query or inside `media`. */
function rule(css: string, selector: string, media?: string): string {
  const mediaStart = css.indexOf("@media");
  const scope = media
    ? css.slice(css.indexOf(media))
    : css.slice(0, mediaStart === -1 ? undefined : mediaStart);
  const start = scope.indexOf(`${selector} {`);
  return start === -1 ? "" : scope.slice(start, scope.indexOf("}", start));
}

const sheet = (name: string) => stylesheets[`./${name}.module.css`];

describe("Home page responsive rules", () => {
  it("switch layout at the two breakpoints of the design only", () => {
    const queries = Object.values(stylesheets).flatMap((css) =>
      Array.from(css.matchAll(/@media[^{]+/g), (match) => match[0].trim()),
    );

    expect(new Set(queries)).toEqual(
      new Set([TABLET, DESKTOP, REDUCED_MOTION]),
    );
  });

  it("put the two columns of the preview side by side from 1280 px only", () => {
    const css = sheet("LivePreview");

    expect(rule(css, ".body")).toContain("flex-direction: column");
    expect(rule(css, ".body", DESKTOP)).toContain("flex-direction: row");
    expect(rule(css, ".sides", DESKTOP)).toContain("flex: 1 1 320px");
    expect(rule(css, ".chartColumn", DESKTOP)).toContain("flex: 2 1 460px");
  });

  it("put the security statement next to the verdicts from 1280 px only", () => {
    const css = sheet("SecurityBlock");

    expect(rule(css, ".section")).toContain("flex-direction: column");
    expect(rule(css, ".section", DESKTOP)).toContain("flex-direction: row");
  });

  it("stack the cards on phones and fit as many columns as the design allows from 768 px", () => {
    expect(rule(sheet("StatsRow"), ".grid")).toContain(
      "grid-template-columns: 1fr",
    );
    expect(rule(sheet("StatsRow"), ".grid", TABLET)).toContain(
      "repeat(auto-fit, minmax(220px, 1fr))",
    );
    expect(rule(sheet("RoundSteps"), ".steps")).toContain(
      "grid-template-columns: 1fr",
    );
    expect(rule(sheet("RoundSteps"), ".steps", TABLET)).toContain(
      "repeat(auto-fit, minmax(170px, 1fr))",
    );
  });

  it("keep the terminal at a fixed height", () => {
    expect(rule(sheet("LivePreview"), ".terminal")).toContain("height: 118px");
  });

  it("clip what slides out of the page without making it a scroll container", () => {
    // `overflow: hidden` would capture the scroll timeline of `.ca-reveal`.
    expect(rule(sheet("HomePage"), ".page")).toContain("overflow-x: clip");
  });

  it("show every name of the marquee, once, when motion is reduced", () => {
    const css = sheet("BuiltWith");

    expect(rule(css, ".group", REDUCED_MOTION)).toContain("flex-wrap: wrap");
    expect(rule(css, '.group[aria-hidden="true"]', REDUCED_MOTION)).toContain(
      "display: none",
    );
    expect(rule(css, ".viewport", REDUCED_MOTION)).toContain(
      "mask-image: none",
    );
  });

  it("set no fixed width a phone could not hold", () => {
    // Widths and minimum widths outside the media queries, in px.
    const phoneWidths = Object.values(stylesheets).flatMap((css) => {
      const mediaStart = css.indexOf("@media");
      const phone = css.slice(0, mediaStart === -1 ? undefined : mediaStart);
      return Array.from(
        phone.matchAll(/(?:^|\s)(?:min-)?width:\s*(\d+)px/g),
        (match) => Number(match[1]),
      );
    });

    for (const width of phoneWidths) {
      expect(width).toBeLessThanOrEqual(320);
    }
  });
});
