import { describe, expect, it } from "vitest";
import appLayout from "./AppLayout.module.css?raw";
import sidebar from "./Sidebar.module.css?raw";

// jsdom applies no layout and no media query, so the responsive behavior of
// design/DESIGN.md §7 cannot be observed here. These checks only guard the
// rules it relies on; how it looks at each width is a manual browser check.

const shellStylesheets = import.meta.glob<string>("./*.css", {
  query: "?raw",
  import: "default",
  eager: true,
});

const DESKTOP = "@media (min-width: 768px)";

/** Declarations of `selector`, outside any media query or inside `media`. */
function rule(css: string, selector: string, media?: string): string {
  const mediaStart = css.indexOf("@media");
  const scope = media
    ? css.slice(css.indexOf(media))
    : css.slice(0, mediaStart === -1 ? undefined : mediaStart);
  const start = scope.indexOf(`${selector} {`);
  return start === -1 ? "" : scope.slice(start, scope.indexOf("}", start));
}

describe("shell responsive rules", () => {
  it("switch layout at 768 px only", () => {
    const queries = Object.values(shellStylesheets).flatMap((css) =>
      Array.from(css.matchAll(/@media[^{]+/g), (match) => match[0].trim()),
    );

    expect(queries.length).toBeGreaterThan(0);
    expect(new Set(queries)).toEqual(new Set([DESKTOP]));
  });

  it("stack the sidebar above the content on phones, side by side from 768 px", () => {
    expect(rule(appLayout, ".layout")).toContain("flex-direction: column");
    expect(rule(appLayout, ".layout", DESKTOP)).toContain(
      "flex-direction: row",
    );
  });

  it("let the main area shrink below its content, so wide blocks never widen the page", () => {
    expect(
      rule(shellStylesheets["./MainContent.module.css"], ".main"),
    ).toContain("min-width: 0");
  });

  it("wrap the sidebar links on phones and stack them in a column from 768 px", () => {
    expect(rule(sidebar, ".nav")).toContain("flex-wrap: wrap");
    expect(rule(sidebar, ".nav", DESKTOP)).toContain("flex-direction: column");
  });

  it("keep the sidebar within the 220-248 px of the design from 768 px", () => {
    const desktop = rule(sidebar, ".sidebar", DESKTOP);

    expect(desktop).toContain("flex: 1 1 220px");
    expect(desktop).toContain("max-width: 248px");
  });

  it("set no fixed width a phone could not hold", () => {
    // Widths and minimum widths outside the desktop media query, in px.
    const phoneWidths = Object.values(shellStylesheets).flatMap((css) => {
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
