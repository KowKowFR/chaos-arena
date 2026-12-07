/** A point of a chart, in the units of the SVG viewBox. */
export interface Point {
  x: number;
  y: number;
}

const coordinate = (value: number) => String(Number(value.toFixed(1)));

/** SVG path through `points`, in order. Empty when there is no point. */
export function linePath(points: readonly Point[]): string {
  return points
    .map(
      ({ x, y }, index) =>
        `${index === 0 ? "M" : "L"}${coordinate(x)} ${coordinate(y)}`,
    )
    .join(" ");
}

/**
 * SVG path of the area between the line through `points` and the horizontal
 * `baseline` (a y coordinate). Empty when there is no point.
 */
export function areaPath(points: readonly Point[], baseline: number): string {
  const first = points[0];
  const last = points[points.length - 1];
  if (!first || !last) {
    return "";
  }
  return `${linePath(points)} L${coordinate(last.x)} ${coordinate(baseline)} L${coordinate(first.x)} ${coordinate(baseline)} Z`;
}
