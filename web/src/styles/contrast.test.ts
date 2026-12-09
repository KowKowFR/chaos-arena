import { describe, expect, it } from "vitest";
import tokens from "../../../design/tokens.css?raw";

// Contrast of what the app paints (design/DESIGN.md §1), computed from
// design/tokens.css: jsdom paints nothing, so a token change is measured here
// rather than on screen. WCAG 2.2 AA: 4.5:1 for text; 3:1 for large text
// (24 px, or 18.66 px bold) and for graphics that carry meaning (lines, dots,
// chips, bars, markers).

type Use = "text" | "large text" | "graphic";

const minimum: Record<Use, number> = {
  text: 4.5,
  "large text": 3,
  graphic: 3,
};

/**
 * Every pairing the app paints, by the rule that applies to it, and where.
 * `"A on B + C"` is A painted on C, itself over the opaque surface B. A layer
 * is a token, or a token and a percentage for its tint
 * `color-mix(in srgb, var(--token) N%, transparent)`.
 */
const pairings: Record<Use, Record<string, string>> = {
  text: {
    "--re on --bg": "Blue's searches: error and wrong results",
    "--re on --sf":
      "traffic map: high readout, slow call label; home: red step, degraded latency",
    "--re on --sf2":
      "reasoning terminal: Red prompt, attack keys; traffic map: slow service",
    "--re on --bg + --reS":
      "Live header, results: live badge; Blue's searches: refused tag",
    "--re on --sf + --reS":
      "home: live pill, refused verdict badge; results: Red advantage pill; Live activity: refused and failed verdicts",
    "--re on --sf2 + --reS": "home: refused verdict badge, highlighted row",
    "--re on --bg + --re 14%": "Blue's searches: declare tag",
    "--bl on --bg": "home: round steps eyebrow",
    "--bl on --sf": "home: blue step number; brand: mono samples",
    "--bl on --sf2": "reasoning terminal: Blue prompt; home preview: actor",
    "--bl on --sf + --blS": "results: Blue advantage pill",
    "--bl on --bg + --bl 14%": "Blue's searches: logs tag",
    "--gr on --bg": "home: security eyebrow; Blue's searches: correct grade",
    "--gr on --sf": "home: green step number, healthy latency",
    "--gr on --bg + --gr 14%": "Blue's searches: k8s tag",
    "--gr on --sf + --gr 14%": "home: allowed verdict badge",
    "--gr on --sf2 + --gr 14%": "home: allowed verdict badge, highlighted row",
    "--am on --bg": "Blue's searches: partial grade",
    "--am on --bg + --am 14%":
      "Live header, home hero: sample badge; Blue's searches: promql tag",
    "--am on --sf + --am 14%":
      "sample and estimate badges in cards (sidebar, home, new match, live, usage)",
    "--tx on --bg": "text on the page",
    "--tx on --sf": "text in cards",
    "--tx on --sf2": "text on insets, terminals, selected sidebar link",
    "--mu on --bg": "captions on the page, sidebar links",
    "--mu on --sf": "captions in cards",
    "--mu on --sf2":
      "earlier terminal lines, neutral badge and pill, stat labels, table head",
    "--mu on --bg + --mu 14%": "Blue's searches: unknown tag",
    "--mu on --sf + --reS": "new match: selected Red option, description",
    "--mu on --sf + --blS": "new match: selected Blue option, description",
    "--mu on --sf + --tx 8%": "new match: selected connection, description",
    "--tx on --bg + --tx 14%": "Blue's searches: action tag",
    "--tx on --bg + --am 14%": "notice above data that could not be refreshed",
    "--tx on --sf + --re 6%": "Live activity: Red's attack step, its text",
    "--mu on --sf + --re 6%":
      "Live activity: Red's attack step, time and masks",
    "--re on --sf + --re 6% + --re 14%":
      "Live activity: the tag of Red's attack step",
    "--am on --sf2 + --am 14%": "Live activity: partial grade in a declaration",
    "--bg on --tx": "primary buttons, home call-to-action band",
    "--bg 70% on --tx": "home call-to-action band: text at opacity .7",
  },
  "large text": {
    "--bl on --bg": "home hero: typed verb, 44 to 84 px / 600",
    "--gr on --sf": 'home stats: the "0", 44 px / 600',
  },
  graphic: {
    "--re on --bg": "logo mark, live dot of the top navigation",
    "--re on --sf":
      "side chip, rounds strip, attack marker, slow call line, state dots",
    "--re on --sf2": "Red share of the token bar, Red caret, results tab dot",
    "--re on --bg + --reS": "live dot in the Live and results badges",
    "--re on --sf + --reS": "Red agent tile mark, live dot in the home pill",
    "--bl on --bg": "logo mark",
    "--bl on --sf":
      "latency line and head dot, flow dots, side chip, rounds, takeaway dot",
    "--bl on --sf + --blS": "latency line over its area, Blue agent tile mark",
    "--bl on --sf2": "Blue share of the token bar, Blue carets, series A bars",
    "--gr on --sf": "status dots, correct diagnosis marker, switch when on",
    "--am on --sf": "latency threshold line and its legend key",
    "--am on --sf + --blS": "latency threshold line across the Blue area",
  },
};

/** Text colors of the design, and the surfaces they are used on. */
const textColors = ["--tx", "--mu", "--re", "--bl", "--gr", "--am"];
const surfaces = ["--bg", "--sf", "--sf2"];

/** Raw sources of every stylesheet written for the web app. */
const stylesheets = import.meta.glob<string>("../**/*.css", {
  query: "?raw",
  import: "default",
  eager: true,
});

/** An sRGB color: channels and alpha from 0 to 1. */
interface Color {
  r: number;
  g: number;
  b: number;
  a: number;
}

type Theme = Map<string, string>;

const transparent: Color = { r: 0, g: 0, b: 0, a: 0 };

const withoutComments = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** Custom properties of the `selector { ... }` block of tokens.css. */
function declarations(selector: string): Theme {
  const css = withoutComments(tokens);
  const start = css.indexOf(`${selector} {`);
  if (start === -1) throw new Error(`no ${selector} block in tokens.css`);
  const body = css.slice(start, css.indexOf("}", start));
  return new Map(
    Array.from(
      body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g),
      (m): [string, string] => [m[1], m[2].trim()],
    ),
  );
}

const light = declarations(".ca");
const themes = [
  { name: "light", theme: light },
  // `.ca.dark` overrides the values of `.ca` it changes.
  { name: "dark", theme: new Map([...light, ...declarations(".ca.dark")]) },
];

/** Splits `a, f(b, c)` at the commas that are not inside parentheses. */
function topLevelArguments(text: string): string[] {
  const parts = [""];
  let depth = 0;
  for (const char of text) {
    if (char === "," && depth === 0) {
      parts.push("");
      continue;
    }
    if (char === "(") depth += 1;
    if (char === ")") depth -= 1;
    parts[parts.length - 1] += char;
  }
  return parts.map((part) => part.trim());
}

/**
 * `color-mix(in srgb, ...)` as CSS Color 5 defines it: percentages normalized
 * to 100 %, channels premultiplied by alpha, mixed, then divided back. Mixed
 * with `transparent`, a color keeps its channels and scales its alpha.
 */
function colorMix(args: string, theme: Theme): Color | undefined {
  const [space, ...colors] = topLevelArguments(args);
  if (space !== "in srgb" || colors.length !== 2) return undefined;
  const [first, second] = colors.map((part) => {
    const match = /^(?:([\d.]+)%\s+)?(.+?)(?:\s+([\d.]+)%)?$/s.exec(part);
    const percent = match?.[1] ?? match?.[3];
    return {
      color: evaluate(match?.[2] ?? "", theme),
      percent: percent === undefined ? undefined : Number(percent),
    };
  });
  if (first.color === undefined || second.color === undefined) return undefined;
  const p1 = first.percent ?? 100 - (second.percent ?? 50);
  const p2 = second.percent ?? 100 - p1;
  const sum = p1 + p2;
  if (sum <= 0) return undefined;
  const c1 = first.color;
  const c2 = second.color;
  const w1 = p1 / sum;
  const w2 = p2 / sum;
  const alpha = c1.a * w1 + c2.a * w2;
  const channel = (key: "r" | "g" | "b") =>
    alpha === 0 ? 0 : (c1[key] * c1.a * w1 + c2[key] * c2.a * w2) / alpha;
  return {
    r: channel("r"),
    g: channel("g"),
    b: channel("b"),
    a: alpha * Math.min(1, sum / 100),
  };
}

/** A CSS color as the browser computes it, or undefined if this file cannot. */
function evaluate(value: string, theme: Theme): Color | undefined {
  const text = value.trim();
  const token = /^var\(\s*(--[\w-]+)\s*\)$/.exec(text)?.[1];
  if (token !== undefined) {
    const declared = theme.get(token);
    return declared === undefined ? undefined : evaluate(declared, theme);
  }
  if (text === "transparent") return transparent;
  const hex = /^#([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.exec(text)?.[1];
  if (hex !== undefined) {
    const pairs =
      hex.length <= 4 ? [...hex].map((d) => d + d) : hex.match(/../g);
    const [r, g, b, a = 255] = (pairs ?? []).map((pair) => parseInt(pair, 16));
    return { r: r / 255, g: g / 255, b: b / 255, a: a / 255 };
  }
  const mix = /^color-mix\((.*)\)$/s.exec(text)?.[1];
  return mix === undefined ? undefined : colorMix(mix, theme);
}

/** `top` painted over `bottom`: source-over in sRGB, as browsers paint. */
function over(top: Color, bottom: Color): Color {
  const a = top.a + bottom.a * (1 - top.a);
  const channel = (key: "r" | "g" | "b") =>
    a === 0 ? 0 : (top[key] * top.a + bottom[key] * bottom.a * (1 - top.a)) / a;
  return { r: channel("r"), g: channel("g"), b: channel("b"), a };
}

/** Relative luminance (WCAG 2.2). */
function luminance({ r, g, b }: Color): number {
  const linear = (c: number) =>
    c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** Contrast ratio of `color` painted on `layers`, from the opaque surface up. */
function contrast(color: Color, layers: Color[]): number {
  const background = layers.reduce((under, top) => over(top, under));
  if (background.a < 1 - 1e-9)
    throw new Error("the bottom layer is not opaque");
  const [lighter, darker] = [
    luminance(over(color, background)),
    luminance(background),
  ].sort((x, y) => y - x);
  return (lighter + 0.05) / (darker + 0.05);
}

/** A layer of a pairing: `--token`, or `--token N%` for its tint. */
function layer(text: string): string {
  const [token, percent] = text.trim().split(/\s+/);
  return percent === undefined
    ? `var(${token})`
    : `color-mix(in srgb, var(${token}) ${percent}, transparent)`;
}

/** Last value of a property in the declarations of a rule. */
function property(body: string, name: string): string | undefined {
  const pattern = new RegExp(`(?:^|[;\\s])${name}\\s*:\\s*([^;]+)`, "g");
  return Array.from(body.matchAll(pattern), (m) =>
    m[1].replace("!important", "").trim(),
  ).at(-1);
}

/** Every rule of the stylesheets: its file, selector and declarations. */
const rules = Object.entries(stylesheets).flatMap(([path, css]) =>
  Array.from(withoutComments(css).matchAll(/([^{}]+)\{([^{}]*)\}/g), (m) => ({
    path,
    selector: m[1].trim(),
    body: m[2],
  })),
);

const rows = (Object.keys(pairings) as Use[]).flatMap((use) =>
  Object.entries(pairings[use]).map(([pairing, where]) => ({
    use,
    pairing,
    where,
  })),
);

describe.each(themes)("contrast in the $name theme", ({ theme }) => {
  function paint(value: string): Color {
    const color = evaluate(value, theme);
    if (color === undefined) throw new Error(`cannot evaluate ${value}`);
    return color;
  }

  it.each(rows)("$use: $pairing ($where)", ({ use, pairing }) => {
    const [color, on] = pairing.split(" on ");
    const ratio = contrast(
      paint(layer(color)),
      on.split(" + ").map((part) => paint(layer(part))),
    );

    expect(ratio, `${pairing}: ${ratio.toFixed(2)}:1`).toBeGreaterThanOrEqual(
      minimum[use],
    );
  });

  it("every text color passes 4.5:1 on each surface", () => {
    const failing = textColors.flatMap((color) =>
      surfaces
        .map((surface) => ({
          surface,
          ratio: contrast(paint(layer(color)), [paint(layer(surface))]),
        }))
        .filter(({ ratio }) => ratio < minimum.text)
        .map(
          ({ surface, ratio }) => `${color} on ${surface}: ${ratio.toFixed(2)}`,
        ),
    );

    expect(failing).toEqual([]);
  });

  it("a color set with its background passes 4.5:1 on each surface", () => {
    // Badges, tags and pills: a tint and the text color of the same rule.
    // A tint may sit on any surface, so each one is checked under it.
    const checked = rules.flatMap(({ path, selector, body }) => {
      const value = property(body, "color");
      const fill = property(body, "background(?:-color)?");
      const color = value === undefined ? undefined : evaluate(value, theme);
      const tint = fill === undefined ? undefined : evaluate(fill, theme);
      if (color === undefined || tint === undefined) return [];
      return surfaces.map((surface) => ({
        rule: `${selector} in ${path} on ${surface}`,
        ratio: contrast(color, [paint(layer(surface)), tint]),
      }));
    });
    const failing = checked
      .filter(({ ratio }) => ratio < minimum.text)
      .map(({ rule, ratio }) => `${rule}: ${ratio.toFixed(2)}`);

    expect(checked.length).toBeGreaterThan(0);
    expect(failing).toEqual([]);
  });
});

describe("the contrast pairings", () => {
  it("cover every token the stylesheets use as a text color", () => {
    const covered = new Set([
      ...textColors,
      ...Object.keys(pairings.text).map((pairing) => pairing.split(/\s/)[0]),
    ]);
    const missing = Object.entries(stylesheets).flatMap(([path, css]) =>
      Array.from(
        withoutComments(css).matchAll(
          /(?:^|[;{\s])color\s*:\s*var\(\s*(--[\w-]+)\s*\)/g,
        ),
        (m) => m[1],
      )
        .filter((token) => light.has(token) && !covered.has(token))
        .map((token) => `${token} in ${path}`),
    );

    expect(missing).toEqual([]);
  });
});
