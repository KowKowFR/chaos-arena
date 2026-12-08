/**
 * Colors of the arena, as the 3D scene and its still picture paint them:
 * sRGB channels from 0 to 1, read from the design tokens and mixed in OKLab
 * so that a blend from neutral to red or blue keeps an even lightness
 * instead of going dark in the middle, as an sRGB blend does.
 */

/** An sRGB color, each channel from 0 to 1. */
export type Rgb = { r: number; g: number; b: number };

type Oklab = { l: number; a: number; b: number };

const clamp01 = (value: number) => Math.min(1, Math.max(0, value));

/**
 * `#RGB`, `#RRGGBB` or the same with an alpha digit pair (ignored), as the
 * tokens are written; `null` for anything else.
 */
export function parseHex(text: string): Rgb | null {
  const hex = /^#([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.exec(text.trim())?.[1];
  if (hex === undefined) {
    return null;
  }
  const pairs =
    hex.length <= 4
      ? Array.from(hex, (digit) => digit + digit)
      : hex.match(/../g);
  const [r, g, b] = (pairs ?? []).map((pair) => parseInt(pair, 16) / 255);
  return { r, g, b };
}

/** `#rrggbb`, each channel rounded to the nearest of 256 steps. */
export function toHex({ r, g, b }: Rgb): string {
  return `#${[r, g, b]
    .map((channel) =>
      Math.round(clamp01(channel) * 255)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;
}

const toLinear = (c: number) =>
  c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;

const fromLinear = (c: number) =>
  c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055;

function toOklab({ r, g, b }: Rgb): Oklab {
  const lr = toLinear(r);
  const lg = toLinear(g);
  const lb = toLinear(b);
  const l = Math.cbrt(
    0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb,
  );
  const m = Math.cbrt(
    0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb,
  );
  const s = Math.cbrt(
    0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb,
  );
  return {
    l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    a: 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    b: 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  };
}

function fromOklab({ l, a, b }: Oklab): Rgb {
  const l3 = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m3 = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s3 = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return {
    r: clamp01(
      fromLinear(4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3),
    ),
    g: clamp01(
      fromLinear(-1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3),
    ),
    b: clamp01(
      fromLinear(-0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3),
    ),
  };
}

/** `from` blended towards `to` by `amount` (0: `from`, 1: `to`), in OKLab. */
export function mixOklab(from: Rgb, to: Rgb, amount: number): Rgb {
  const t = clamp01(amount);
  if (t === 0) {
    return { ...from };
  }
  if (t === 1) {
    return { ...to };
  }
  const a = toOklab(from);
  const b = toOklab(to);
  return fromOklab({
    l: a.l + (b.l - a.l) * t,
    a: a.a + (b.a - a.a) * t,
    b: a.b + (b.b - a.b) * t,
  });
}

/** Each channel of `color` multiplied by `factor`, kept within [0, 1]. */
export function scale(color: Rgb, factor: number): Rgb {
  return {
    r: clamp01(color.r * factor),
    g: clamp01(color.g * factor),
    b: clamp01(color.b * factor),
  };
}

/**
 * Color of the rack's lights for a lead mix (`leadMix`, from −1 to +1):
 * `neutral` when level, blended towards `red` below 0 and `blue` above, all
 * the way at ±1.
 */
export function rackLight(
  mix: number,
  colors: { neutral: Rgb; red: Rgb; blue: Rgb },
): Rgb {
  return mixOklab(
    colors.neutral,
    mix < 0 ? colors.red : colors.blue,
    Math.abs(mix),
  );
}
