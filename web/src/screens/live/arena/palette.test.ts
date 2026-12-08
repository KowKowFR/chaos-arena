import { describe, expect, it } from "vitest";
import tokens from "../../../../../design/tokens.css?raw";
import { parseHex, type Rgb } from "./color.ts";
import {
  PALETTE_TOKENS,
  readPalette,
  samePalette,
  sceneColors,
  type ArenaPalette,
  type PaletteToken,
} from "./palette.ts";

/** Custom properties of a block of design/tokens.css. */
function block(selector: string): Map<string, string> {
  const css = tokens.replace(/\/\*[\s\S]*?\*\//g, "");
  const start = css.indexOf(`${selector} {`);
  const body = css.slice(start, css.indexOf("}", start));
  return new Map(
    Array.from(body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g), (m) => [
      m[1],
      m[2].trim(),
    ]),
  );
}

const light = block(".ca");
const dark = new Map([...light, ...block(".ca.dark")]);

/** The palette the page gives in each theme. */
const palettes: Record<"light" | "dark", ArenaPalette> = {
  light: readPalette((token) => light.get(token) ?? "", false),
  dark: readPalette((token) => dark.get(token) ?? "", true),
};

const token = (theme: Map<string, string>, name: PaletteToken) =>
  parseHex(theme.get(name) ?? "") as Rgb;

describe("readPalette", () => {
  it("reads every token the scene paints with, from the page", () => {
    for (const name of PALETTE_TOKENS) {
      expect(palettes.light.tokens[name]).toEqual(token(light, name));
      expect(palettes.dark.tokens[name]).toEqual(token(dark, name));
    }
    expect(palettes.light.dark).toBe(false);
    expect(palettes.dark.dark).toBe(true);
  });

  it("paints a token it cannot read in mid grey", () => {
    const palette = readPalette(
      (name) => (name === "--re" ? "#BA162A" : ""),
      false,
    );

    expect(palette.tokens["--re"]).toEqual(parseHex("#BA162A"));
    expect(palette.tokens["--bl"]).toEqual({ r: 0.5, g: 0.5, b: 0.5 });
  });
});

describe("samePalette", () => {
  it("tells palettes apart by theme and by any token", () => {
    expect(samePalette(palettes.light, palettes.light)).toBe(true);
    expect(
      samePalette(
        palettes.light,
        readPalette((t) => light.get(t) ?? "", false),
      ),
    ).toBe(true);
    expect(samePalette(palettes.light, palettes.dark)).toBe(false);
    const changed = readPalette(
      (t) => (t === "--bl" ? "#000000" : (light.get(t) ?? "")),
      false,
    );
    expect(samePalette(palettes.light, changed)).toBe(false);
  });
});

describe("sceneColors", () => {
  it.each(["light", "dark"] as const)(
    "paints the sides with --re and --bl, and the beacon from --gr and --am (%s)",
    (theme) => {
      const colors = sceneColors(palettes[theme]);
      const values = theme === "light" ? light : dark;

      expect(colors.side.red).toEqual(token(values, "--re"));
      expect(colors.side.blue).toEqual(token(values, "--bl"));
      // A lamp: the accent itself in dark, lifted a little in light.
      const green = token(values, "--gr");
      const amber = token(values, "--am");
      if (theme === "dark") {
        expect(colors.healthy).toEqual(green);
        expect(colors.fault).toEqual(amber);
      } else {
        expect(colors.healthy.g).toBeGreaterThan(green.g);
        expect(colors.fault.r).toBeGreaterThan(amber.r);
      }
    },
  );

  it("lights a level rack near white, on a dark rack, in both themes", () => {
    for (const palette of [palettes.light, palettes.dark]) {
      const colors = sceneColors(palette);
      const brightness = (c: Rgb) => (c.r + c.g + c.b) / 3;

      expect(brightness(colors.neutralLight)).toBeGreaterThan(0.9);
      expect(brightness(colors.rack)).toBeLessThan(0.25);
      expect(brightness(colors.screen)).toBeLessThan(0.1);
    }
  });

  it("gives every role a color within range", () => {
    for (const palette of [palettes.light, palettes.dark]) {
      const colors = sceneColors(palette);
      const all = Object.values(colors).flatMap(
        (value: Rgb | Record<string, Rgb>) =>
          "r" in value ? [value as Rgb] : Object.values(value),
      );
      for (const color of all) {
        for (const channel of [color.r, color.g, color.b]) {
          expect(channel).toBeGreaterThanOrEqual(0);
          expect(channel).toBeLessThanOrEqual(1);
        }
      }
    }
  });
});
