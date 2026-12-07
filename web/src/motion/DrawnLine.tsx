import styles from "./DrawnLine.module.css";
import { areaPath, linePath, type Point } from "./linePath.ts";

interface DrawnLineProps {
  /** The points received so far, oldest first, in viewBox units. */
  points: readonly Point[];
  /** The y coordinate closing the tinted area. No area without it. */
  baseline?: number;
  /** The head dot glides to each new point over this time, in ms. */
  headMs: number;
}

/**
 * Line drawing (design/DESIGN.md §5): a line that extends as points arrive,
 * with a head dot on the latest one. Render it inside an `<svg>`; the
 * caller owns the frame (viewBox, grid, thresholds) and feeds the points.
 */
export function DrawnLine({ points, baseline, headMs }: DrawnLineProps) {
  const head = points[points.length - 1];
  if (!head) {
    return null;
  }

  return (
    <>
      {baseline !== undefined && (
        <path className={styles.area} d={areaPath(points, baseline)} />
      )}
      <path className={styles.line} d={linePath(points)} />
      <g
        style={{
          transform: `translate(${head.x}px, ${head.y}px)`,
          transition: `transform ${headMs}ms linear`,
        }}
      >
        <circle className={styles.halo} r="9" />
        <circle className={styles.dot} r="4.5" />
      </g>
    </>
  );
}
