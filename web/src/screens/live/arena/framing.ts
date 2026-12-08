/**
 * How the arena is framed and how often it is drawn: numbers the stage uses
 * to keep the scene whole at any width and cheap to render.
 */

/** Frames drawn per second at most, while something moves. */
export const MAX_FPS = 30;

/** Device pixels per CSS pixel at most: sharp enough, a third of the pixels of 3×. */
export const MAX_PIXEL_RATIO = 1.5;

/**
 * The engine's hardware scaling level for a screen of `devicePixelRatio`:
 * the inverse of the pixel ratio, capped at {@link MAX_PIXEL_RATIO} and
 * never below one device pixel per CSS pixel.
 */
export function hardwareScaling(devicePixelRatio: number): number {
  const ratio =
    Number.isFinite(devicePixelRatio) && devicePixelRatio > 0
      ? devicePixelRatio
      : 1;
  return 1 / Math.min(Math.max(ratio, 1), MAX_PIXEL_RATIO);
}

/**
 * Whether a frame is due at `now` when the last one was drawn at `last`
 * (milliseconds): at most {@link MAX_FPS} a second. The tolerance absorbs
 * the jitter of the display's own refresh, so a 60 Hz screen draws every
 * other refresh rather than every third.
 */
export function frameDue(now: number, last: number): boolean {
  return now - last >= 1000 / MAX_FPS - 4;
}

/** Vertical field of view of the camera, in radians: a calm, diorama look. */
export const CAMERA_FOV = 0.5;

/** A point in the world, in metres. */
export type Point = [number, number, number];

/** Share of the canvas kept free around the stage, on each side. */
const MARGIN = 0.05;

const dot = (a: Point, b: Point) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const minus = (a: Point, b: Point): Point => [
  a[0] - b[0],
  a[1] - b[1],
  a[2] - b[2],
];
const cross = (a: Point, b: Point): Point => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
];
const unit = (a: Point): Point => {
  const length = Math.hypot(...a);
  return [a[0] / length, a[1] / length, a[2] / length];
};

/**
 * How far from `target` the camera stands, along the direction `from`
 * (pointing from the target to the camera), so that every one of `points`
 * is in view on a canvas of `aspect` (width over height), with a margin: as
 * close as possible, so the stage fills the height of a wide canvas and the
 * width of a narrow one.
 *
 * The camera looks at `target` with a vertical field of view `fov` and the
 * world's Y up. A point at depth `z` is in view when its offsets across and
 * up the view are within `z × tan(fov / 2)`, scaled by the aspect across.
 */
export function fitDistance(
  points: readonly Point[],
  target: Point,
  from: Point,
  fov: number,
  aspect: number,
): number {
  const forward = unit([-from[0], -from[1], -from[2]]);
  const right = unit(cross([0, 1, 0], forward));
  const up = cross(forward, right);
  const tanUp = Math.tan(fov / 2) * (1 - MARGIN);
  const tanAcross = tanUp * Math.max(aspect, 0.2);
  let distance = 0;
  for (const point of points) {
    const offset = minus(point, target);
    const needed =
      Math.max(
        Math.abs(dot(offset, right)) / tanAcross,
        Math.abs(dot(offset, up)) / tanUp,
      ) - dot(offset, forward);
    distance = Math.max(distance, needed);
  }
  return distance;
}
