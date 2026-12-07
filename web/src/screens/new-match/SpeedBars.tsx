import { messages } from "../../i18n/index.ts";
import type { Side } from "../../types/index.ts";
import styles from "./SpeedBars.module.css";

interface SpeedBarsProps {
  /** Relative speed of the model, from 1 (slowest) to 3 (fastest). */
  speed: 1 | 2 | 3;
  /** Side whose color fills the bars. */
  side: Side;
}

const bars = [1, 2, 3] as const;

/**
 * 3-bar speed indicator of a model row (design/DESIGN.md §6.3). The bars are
 * decorative; assistive technology reads the hidden text next to them.
 */
export function SpeedBars({ speed, side }: SpeedBarsProps) {
  return (
    <span className={`${styles.bars} ${styles[side]}`}>
      <span className={styles.text}>{messages.newMatch.speed[speed]}</span>
      {bars.map((bar) => (
        <span
          key={bar}
          className={bar <= speed ? `${styles.bar} ${styles.on}` : styles.bar}
          aria-hidden="true"
        />
      ))}
    </span>
  );
}
