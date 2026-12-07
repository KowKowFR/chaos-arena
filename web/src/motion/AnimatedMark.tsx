import styles from "./AnimatedMark.module.css";
import "./motion.css";

interface AnimatedMarkProps {
  /** Width and height in px. */
  size?: number;
  /** Accessible name. Without it the mark is decorative and hidden. */
  label?: string;
}

/**
 * The animated logo mark (design/DESIGN.md §2), drawn inline so its colors
 * follow the theme: two chevrons facing each other around a dot, inside a
 * dashed ring.
 */
export function AnimatedMark({ size = 96, label }: AnimatedMarkProps) {
  const naming = label
    ? ({ role: "img", "aria-label": label } as const)
    : ({ "aria-hidden": true } as const);

  return (
    <svg width={size} height={size} viewBox="0 0 64 64" {...naming}>
      <circle
        className={`motion-spin ${styles.ring}`}
        cx="32"
        cy="32"
        r="29"
        strokeWidth="2"
        strokeDasharray="3 5"
      />
      <circle
        className={styles.orbit}
        cx="32"
        cy="32"
        r="22"
        strokeWidth="0.8"
      />
      <path className={styles.red} d="M12 18h7l8 14-8 14h-7l8-14z" />
      <path className={styles.blue} d="M52 18h-7l-8 14 8 14h7l-8-14z" />
      <circle
        className={`motion-halo ${styles.halo}`}
        cx="32"
        cy="32"
        r="3.6"
      />
      <circle className={styles.dot} cx="32" cy="32" r="3.6" />
    </svg>
  );
}
