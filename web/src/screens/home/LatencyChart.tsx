import { useMemo } from "react";
import { DrawnLine } from "../../motion/DrawnLine.tsx";
import type { Point } from "../../motion/linePath.ts";
import styles from "./LivePreview.module.css";

// Geometry of the mockup: a 600 × 190 frame, one sample every 10 units,
// 800 ms spread over 165 units above the baseline at 175.
const WIDTH = 600;
const HEIGHT = 190;
const STEP_X = 10;
const GRID_Y = [47, 95, 142];
const THRESHOLD_Y = 119;

const toY = (latencyMs: number) =>
  Number((175 - (latencyMs / 800) * 165).toFixed(1));

interface LatencyChartProps {
  /** p95 in ms, one value per second since the round started. */
  seriesMs: readonly number[];
  /** Accessible description of the curve. */
  label: string;
  /** The head dot reaches each new value over this time, in ms. */
  headMs: number;
}

/**
 * p95 latency chart of the live preview (design/DESIGN.md §6.2): grid, amber
 * threshold line, and the Blue series drawing itself with a moving head dot.
 */
export function LatencyChart({ seriesMs, label, headMs }: LatencyChartProps) {
  const points = useMemo<Point[]>(
    () =>
      seriesMs.map((latencyMs, second) => ({
        x: second * STEP_X,
        y: toY(latencyMs),
      })),
    [seriesMs],
  );

  return (
    <svg
      className={styles.chart}
      viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
      role="img"
      aria-label={label}
    >
      {GRID_Y.map((y) => (
        <line key={y} className={styles.grid} x1="0" y1={y} x2={WIDTH} y2={y} />
      ))}
      <line
        className={styles.threshold}
        x1="0"
        y1={THRESHOLD_Y}
        x2={WIDTH}
        y2={THRESHOLD_Y}
      />
      <DrawnLine points={points} baseline={HEIGHT} headMs={headMs} />
    </svg>
  );
}
