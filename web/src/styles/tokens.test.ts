import { describe, expect, it } from "vitest";
import tokens from "../../../design/tokens.css?raw";

// Raw sources of every stylesheet written for the web app.
const stylesheets = import.meta.glob<string>("../**/*.css", {
  query: "?raw",
  import: "default",
  eager: true,
});

function declaredProperties(css: string): Set<string> {
  return new Set(Array.from(css.matchAll(/(--[\w-]+)\s*:/g), (m) => m[1]));
}

function block(css: string, selector: string): string {
  const start = css.indexOf(`${selector} {`);
  return start === -1 ? "" : css.slice(start, css.indexOf("}", start));
}

describe("design tokens", () => {
  it("are reachable from the web app", () => {
    expect(tokens).toContain("--bg:");
    expect(Object.keys(stylesheets)).toContain("./base.css");
  });

  it("define the light theme on .ca and the dark theme on .ca.dark", () => {
    // The theme module and index.html rely on these two selectors.
    const light = declaredProperties(block(tokens, ".ca"));
    const dark = declaredProperties(block(tokens, ".ca.dark"));

    expect(light.size).toBeGreaterThan(0);
    expect(dark.size).toBeGreaterThan(0);
    for (const property of dark) {
      expect(light, `${property} has no light value`).toContain(property);
    }
  });

  it("cover every custom property the stylesheets read", () => {
    // A misspelt var() fails silently in the browser, in both themes.
    // Properties set from a style attribute need a var(--name, fallback).
    const known = declaredProperties(tokens);
    for (const css of Object.values(stylesheets)) {
      declaredProperties(css).forEach((property) => known.add(property));
    }

    const unknown = Object.entries(stylesheets).flatMap(([path, css]) =>
      Array.from(css.matchAll(/var\(\s*(--[\w-]+)\s*\)/g), (m) => m[1])
        .filter((property) => !known.has(property))
        .map((property) => `${property} in ${path}`),
    );

    expect(unknown).toEqual([]);
  });
});
