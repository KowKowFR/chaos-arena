import { describe, expect, it } from "vitest";
import badge from "./Badge.module.css?raw";
import card from "./Card.module.css?raw";
import optionGroup from "./OptionGroup.module.css?raw";
import segmentedControl from "./SegmentedControl.module.css?raw";
import sideChip from "./SideChip.module.css?raw";

// jsdom applies no layout and paints nothing, so how the components look
// cannot be observed here. These checks only pin the numbers and tokens of
// design/DESIGN.md §4; the rendering is a manual browser check.

/** Declarations of the first rule whose selector is exactly `selector`. */
function rule(css: string, selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  return start === -1 ? "" : css.slice(start, css.indexOf("}", start));
}

describe("components against design/DESIGN.md §4", () => {
  it("card: --sf surface, 1 px --bd border, radius 18", () => {
    const surface = rule(card, ".card");

    expect(surface).toContain("background: var(--sf)");
    expect(surface).toContain("border: 1px solid var(--bd)");
    expect(surface).toContain("border-radius: var(--radius-lg)");
  });

  it("segmented control: --sf2 track with padding 4 and radius 10, raised --sf segment", () => {
    const track = rule(segmentedControl, ".track");
    const active = rule(segmentedControl, '.segment[aria-pressed="true"]');

    expect(track).toContain("background: var(--sf2)");
    expect(track).toContain("padding: 4px");
    expect(track).toContain("border-radius: 10px");
    expect(active).toContain("background: var(--sf)");
    expect(active).toContain("box-shadow:");
  });

  it("option row: 18 px dot, 5 px colored border when selected", () => {
    const dot = rule(optionGroup, ".dot");

    expect(dot).toContain("width: 18px");
    expect(dot).toContain("height: 18px");
    expect(rule(optionGroup, ".selected .dot")).toContain(
      "border: 5px solid var(--option-accent)",
    );
  });

  it("option row: colored border, tinted background and 3 px tinted ring when selected", () => {
    const selected = rule(optionGroup, ".selected");

    expect(selected).toContain("border-color: var(--option-accent)");
    expect(selected).toContain("background: var(--option-tint)");
    expect(selected).toContain("--option-ring: 0 0 0 3px var(--option-tint)");
    expect(rule(optionGroup, ".option")).toContain(
      "box-shadow: var(--option-ring)",
    );
  });

  it("option row: each side selects with its own color and tint", () => {
    expect(rule(optionGroup, ".red")).toContain("--option-accent: var(--re)");
    expect(rule(optionGroup, ".red")).toContain("--option-tint: var(--reS)");
    expect(rule(optionGroup, ".blue")).toContain("--option-accent: var(--bl)");
    expect(rule(optionGroup, ".blue")).toContain("--option-tint: var(--blS)");
  });

  it("badge: 12 px / 500, padding 3 x 9, radius 999, tinted tones", () => {
    const base = rule(badge, ".badge");

    expect(base).toContain("font-size: 12px");
    expect(base).toContain("font-weight: 500");
    expect(base).toContain("padding: 3px 9px");
    expect(base).toContain("border-radius: 999px");
    expect(rule(badge, ".red")).toContain("background: var(--reS)");
    expect(rule(badge, ".blue")).toContain("background: var(--blS)");
    expect(rule(badge, ".green")).toContain("var(--gr) 14%");
    expect(rule(badge, ".amber")).toContain("var(--am) 14%");
  });

  it("side chip: 8 x 8 px square, radius 3, in the color of the side", () => {
    const chip = rule(sideChip, ".chip");

    expect(chip).toContain("width: 8px");
    expect(chip).toContain("height: 8px");
    expect(chip).toContain("border-radius: 3px");
    expect(rule(sideChip, ".red")).toContain("background: var(--re)");
    expect(rule(sideChip, ".blue")).toContain("background: var(--bl)");
  });
});
