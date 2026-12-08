/**
 * The colors of the 3D scene, all of them derived from the design tokens
 * (design/tokens.css), read from the page so that the scene follows the
 * light and dark themes and any change of a token.
 */
import type { Side } from "../../../types/index.ts";
import { mixOklab, parseHex, type Rgb } from "./color.ts";

/** The tokens the scene is painted with. */
export const PALETTE_TOKENS = [
  "--bg",
  "--sf",
  "--sf2",
  "--bd",
  "--tx",
  "--mu",
  "--re",
  "--bl",
  "--gr",
  "--am",
] as const;

export type PaletteToken = (typeof PALETTE_TOKENS)[number];

/** The tokens as colors, and the theme they belong to. */
export type ArenaPalette = {
  dark: boolean;
  tokens: Record<PaletteToken, Rgb>;
};

/**
 * What a token that cannot be read is painted with: a mid grey, so that the
 * scene stays legible. The page always defines the tokens; this only covers
 * an environment without the stylesheet.
 */
const UNREADABLE: Rgb = { r: 0.5, g: 0.5, b: 0.5 };

/**
 * The palette, from `read`, which returns the value of a custom property of
 * the page (`getComputedStyle(document.documentElement).getPropertyValue`).
 */
export function readPalette(
  read: (token: PaletteToken) => string,
  dark: boolean,
): ArenaPalette {
  const tokens = {} as Record<PaletteToken, Rgb>;
  for (const token of PALETTE_TOKENS) {
    tokens[token] = parseHex(read(token)) ?? UNREADABLE;
  }
  return { dark, tokens };
}

/** Whether two palettes paint the same: the scene recolors only then. */
export function samePalette(a: ArenaPalette, b: ArenaPalette): boolean {
  return (
    a.dark === b.dark &&
    PALETTE_TOKENS.every((token) => {
      const x = a.tokens[token];
      const y = b.tokens[token];
      return x.r === y.r && x.g === y.g && x.b === y.b;
    })
  );
}

/** Every color of the scene, by role. */
export type SceneColors = {
  /** Top of the platform. */
  floor: Rgb;
  /** The dashed ring around it, as the ring of the logo mark. */
  ring: Rgb;
  desk: Rgb;
  deskLegs: Rgb;
  chair: Rgb;
  /** Monitors and keyboards. */
  device: Rgb;
  /** Key caps at rest. */
  key: Rgb;
  /** The glass of a screen, behind its lines of code. */
  screen: Rgb;
  rack: Rgb;
  /** The servers in the rack. */
  rackUnit: Rgb;
  trousers: Rgb;
  /** Inside the hood. */
  face: Rgb;
  hands: Rgb;
  /** Hoodies, sleeves and what lights up on each side. */
  side: Record<Side, Rgb>;
  /** The rack's lights when the sides are level. */
  neutralLight: Rgb;
  /** The beacon on the rack: no fault. */
  healthy: Rgb;
  /** The beacon on the rack: the attack has landed, a fault is active. */
  fault: Rgb;
  /** Soft shadows under the furniture and the rack. */
  shadow: Rgb;
  /** Ambient light from above and from the floor. */
  sky: Rgb;
  ground: Rgb;
};

/**
 * The colors of the scene in `palette`. Surfaces come from the neutral
 * tokens, the sides from `--re` and `--bl`, the beacon from `--gr` (healthy)
 * and `--am` (threshold crossed), as everywhere in the product
 * (design/DESIGN.md §1). Furniture and devices are dark in both themes, so
 * that the screens and the rack's lights stand out.
 */
export function sceneColors({ dark, tokens: t }: ArenaPalette): SceneColors {
  const ink = t["--tx"];
  const muted = t["--mu"];
  return {
    floor: t["--bd"],
    ring: mixOklab(t["--sf"], muted, 0.55),
    desk: dark ? mixOklab(t["--bd"], muted, 0.3) : t["--sf"],
    deskLegs: dark ? t["--sf"] : mixOklab(ink, muted, 0.3),
    chair: dark
      ? mixOklab(t["--bg"], t["--bd"], 0.5)
      : mixOklab(ink, muted, 0.3),
    device: dark ? t["--bg"] : mixOklab(ink, muted, 0.12),
    key: dark ? mixOklab(t["--bd"], muted, 0.25) : t["--bd"],
    screen: dark ? t["--bg"] : ink,
    rack: dark
      ? mixOklab(t["--sf2"], t["--bd"], 0.6)
      : mixOklab(ink, muted, 0.14),
    rackUnit: dark
      ? mixOklab(t["--bd"], muted, 0.2)
      : mixOklab(ink, muted, 0.32),
    trousers: dark ? t["--sf"] : mixOklab(ink, muted, 0.22),
    face: dark ? t["--bg"] : ink,
    hands: dark ? muted : mixOklab(muted, t["--bd"], 0.55),
    side: { red: t["--re"], blue: t["--bl"] },
    neutralLight: dark ? ink : t["--bg"],
    // Lamps: the light theme's darker accents, lifted a little to glow.
    healthy: dark ? t["--gr"] : mixOklab(t["--gr"], t["--bg"], 0.3),
    fault: dark ? t["--am"] : mixOklab(t["--am"], t["--bg"], 0.3),
    shadow: dark ? t["--bg"] : mixOklab(ink, muted, 0.4),
    sky: dark ? mixOklab(ink, t["--bl"], 0.12) : t["--sf"],
    ground: dark ? t["--sf2"] : t["--bd"],
  };
}
