import { describe, expect, it } from "vitest";
import page from "./NewMatchPage.module.css?raw";

// jsdom applies no layout and no media query, so the responsive behavior of
// design/DESIGN.md §7 cannot be observed here. These checks only guard the
// rules it relies on; how it looks at each width is a manual browser check.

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
  const start = scope.indexOf(`${selector} {`);
  return start === -1 ? "" : scope.slice(start, scope.indexOf("}", start));
}

describe("New match responsive rules", () => {
  it("use the breakpoints of the shell only: 768 px and 1280 px", () => {
    const queries = Object.values(screenStylesheets).flatMap((css) =>
      Array.from(css.matchAll(/@media[^{]+/g), (match) => match[0].trim()),
    );

    expect(new Set(queries)).toEqual(new Set([TABLET, DESKTOP]));
  });

  it("pad the page by 24 px on phones and as the mockup from 768 px", () => {
    expect(rule(page, ".page")).toContain("padding: 24px");
    expect(rule(page, ".page", TABLET)).toContain("padding: 44px 52px 64px");
    expect(rule(page, ".content")).toContain("max-width: 1060px");
  });

  it("stack the two side cards below 1280 px and pair them from there", () => {
    expect(rule(page, ".sides")).toContain(
      "grid-template-columns: minmax(0, 1fr)",
    );
    expect(rule(page, ".sides", DESKTOP)).toContain(
      "grid-template-columns: repeat(2, minmax(0, 1fr))",
    );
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
