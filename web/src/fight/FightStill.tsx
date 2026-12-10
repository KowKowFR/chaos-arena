import { messages } from "../i18n/index.ts";
import styles from "./Fight.module.css";

const t = messages.fight;

interface FightStillProps {
  /** Why there is no 3D, when it is worth saying. */
  note?: string;
  /** Offers to reload the page: the 3D code did not download. */
  reload?: boolean;
}

/**
 * The fight as a drawing, where the 3D cannot be shown: the ring, Red on
 * the left, Blue on the right, gloves up. Colours from the design tokens.
 */
export function FightStill({ note, reload = false }: FightStillProps) {
  return (
    <div className={styles.still}>
      <svg
        className={styles.illustration}
        viewBox="0 0 400 200"
        aria-hidden="true"
      >
        <ellipse cx="200" cy="172" rx="170" ry="20" className={styles.mat} />
        <g className={styles.ropes}>
          <line x1="40" y1="90" x2="360" y2="90" />
          <line x1="40" y1="115" x2="360" y2="115" />
          <line x1="40" y1="140" x2="360" y2="140" />
        </g>
        <rect
          x="32"
          y="72"
          width="10"
          height="100"
          rx="5"
          className={styles.redFill}
        />
        <rect
          x="358"
          y="72"
          width="10"
          height="100"
          rx="5"
          className={styles.blueFill}
        />
        {(["red", "blue"] as const).map((side) => {
          const x = side === "red" ? 150 : 250;
          const facing = side === "red" ? 1 : -1;
          const fill = side === "red" ? styles.redFill : styles.blueFill;
          return (
            <g key={side}>
              <ellipse
                cx={x}
                cy="170"
                rx="26"
                ry="5"
                className={styles.shadow}
              />
              <circle cx={x} cy="58" r="13" className={styles.skin} />
              <rect
                x={x - 14}
                y="72"
                width="28"
                height="44"
                rx="12"
                className={fill}
              />
              <rect
                x={x - 12}
                y="112"
                width="24"
                height="16"
                rx="6"
                className={styles.shorts}
              />
              <line
                x1={x - 6}
                y1="128"
                x2={x - 14}
                y2="168"
                className={styles.leg}
              />
              <line
                x1={x + 6}
                y1="128"
                x2={x + 14}
                y2="168"
                className={styles.leg}
              />
              <line
                x1={x}
                y1="80"
                x2={x + 22 * facing}
                y2="70"
                className={styles.arm}
              />
              <circle cx={x + 26 * facing} cy="64" r="9" className={fill} />
              <circle cx={x + 14 * facing} cy="78" r="8" className={fill} />
            </g>
          );
        })}
      </svg>
      {note !== undefined && (
        <p className={styles.note}>
          {note}{" "}
          {reload && (
            <button
              type="button"
              className={styles.reload}
              onClick={() => window.location.reload()}
            >
              {t.reload}
            </button>
          )}
        </p>
      )}
    </div>
  );
}
