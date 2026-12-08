import { describe, expect, it } from "vitest";
import {
  MAX_FPS,
  MAX_PIXEL_RATIO,
  fitDistance,
  frameDue,
  hardwareScaling,
  type Point,
} from "./framing.ts";

describe("hardwareScaling", () => {
  it("renders at the screen's pixel ratio up to the cap", () => {
    expect(hardwareScaling(1)).toBe(1);
    expect(hardwareScaling(1.25)).toBe(1 / 1.25);
    expect(hardwareScaling(MAX_PIXEL_RATIO)).toBe(1 / MAX_PIXEL_RATIO);
  });

  it("caps a dense screen at the maximum pixel ratio", () => {
    expect(hardwareScaling(2)).toBe(1 / MAX_PIXEL_RATIO);
    expect(hardwareScaling(3)).toBe(1 / MAX_PIXEL_RATIO);
  });

  it("never draws below one pixel per CSS pixel, or from a bad ratio", () => {
    expect(hardwareScaling(0.5)).toBe(1);
    expect(hardwareScaling(0)).toBe(1);
    expect(hardwareScaling(Number.NaN)).toBe(1);
  });
});

describe("frameDue", () => {
  it(`draws at most ${MAX_FPS} frames a second`, () => {
    expect(frameDue(1000, 1000)).toBe(false);
    // A 60 Hz display: every other refresh.
    expect(frameDue(1016.7, 1000)).toBe(false);
    expect(frameDue(1033.4, 1000)).toBe(true);
    // A 144 Hz display: every fifth refresh.
    expect(frameDue(1000 + 4 * 6.94, 1000)).toBe(false);
    expect(frameDue(1000 + 5 * 6.94, 1000)).toBe(true);
  });
});

describe("fitDistance", () => {
  const target: Point = [0, 1, 0];
  const from: Point = [0, 0.4, -1];
  const fov = 0.5;
  const stage: Point[] = [
    [-2.5, 0, 0.5],
    [2.5, 0, 0.5],
    [-2.5, 1.8, -0.5],
    [2.5, 1.8, -0.5],
    [0, 2, 0.3],
  ];

  /** Whether `point` is in view from `distance`, by projecting it. */
  function inView(point: Point, distance: number, aspect: number): boolean {
    const length = Math.hypot(...from);
    const back: Point = [from[0] / length, from[1] / length, from[2] / length];
    const camera: Point = [
      target[0] + back[0] * distance,
      target[1] + back[1] * distance,
      target[2] + back[2] * distance,
    ];
    const forward: Point = [-back[0], -back[1], -back[2]];
    const right: Point = [forward[2], 0, -forward[0]];
    const rightLength = Math.hypot(...right);
    const r: Point = [right[0] / rightLength, 0, right[2] / rightLength];
    const up: Point = [
      forward[1] * r[2] - forward[2] * r[1],
      forward[2] * r[0] - forward[0] * r[2],
      forward[0] * r[1] - forward[1] * r[0],
    ];
    const offset: Point = [
      point[0] - camera[0],
      point[1] - camera[1],
      point[2] - camera[2],
    ];
    const dot = (a: Point, b: Point) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    const depth = dot(offset, forward);
    const tan = Math.tan(fov / 2);
    return (
      depth > 0 &&
      Math.abs(dot(offset, up)) <= depth * tan + 1e-9 &&
      Math.abs(dot(offset, r)) <= depth * tan * aspect + 1e-9
    );
  }

  it.each([0.6, 1, 1.8, 4.2])(
    "keeps every point in view at aspect %s",
    (aspect) => {
      const distance = fitDistance(stage, target, from, fov, aspect);
      for (const point of stage) {
        expect(inView(point, distance, aspect)).toBe(true);
      }
      // And it is about as close as it can be: a little closer loses a point.
      expect(
        stage.every((point) => inView(point, distance * 0.9, aspect)),
      ).toBe(false);
    },
  );

  it("stands back on a narrow canvas and comes closer on a wide one", () => {
    const narrow = fitDistance(stage, target, from, fov, 0.6);
    const square = fitDistance(stage, target, from, fov, 1);
    const wide = fitDistance(stage, target, from, fov, 4.2);
    expect(narrow).toBeGreaterThan(square);
    expect(square).toBeGreaterThan(wide);
  });

  it("needs no distance for the target alone", () => {
    expect(fitDistance([target], target, from, fov, 2)).toBe(0);
  });
});
