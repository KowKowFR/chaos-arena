import type { CSSProperties } from "react";
import type { Side } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import styles from "./ArenaCard.module.css";
import type { ArenaView } from "./view.ts";

/** One station seen from the front: chair, desk, monitor, keyboard and hacker. */
function Station({ side }: { side: Side }) {
  return (
    <g
      className={styles[side]}
      transform={side === "blue" ? "translate(1000 0) scale(-1 1)" : undefined}
    >
      <ellipse className={styles.shade} cx="285" cy="230" rx="120" ry="14" />
      {/* Chair */}
      <rect
        className={styles.chair}
        x="183"
        y="122"
        width="9"
        height="62"
        rx="4"
      />
      <rect
        className={styles.chair}
        x="188"
        y="174"
        width="58"
        height="9"
        rx="3"
      />
      <rect className={styles.chair} x="212" y="183" width="6" height="36" />
      <rect
        className={styles.chair}
        x="192"
        y="219"
        width="46"
        height="6"
        rx="3"
      />
      {/* Legs */}
      <path className={styles.trousers} d="M218 178 L266 180 L268 226" />
      {/* Desk */}
      <rect className={styles.deskLeg} x="262" y="166" width="7" height="62" />
      <rect className={styles.deskLeg} x="371" y="166" width="7" height="62" />
      <rect
        className={styles.desk}
        x="252"
        y="159"
        width="134"
        height="8"
        rx="2"
      />
      {/* Keyboard and monitor, its screen turned to the hacker */}
      <rect
        className={styles.device}
        x="296"
        y="154"
        width="44"
        height="5"
        rx="1.5"
      />
      <rect
        className={styles.device}
        x="351"
        y="150"
        width="20"
        height="9"
        rx="2"
      />
      <rect
        className={styles.device}
        x="356"
        y="100"
        width="12"
        height="54"
        rx="2"
      />
      <rect
        className={styles.screen}
        x="349"
        y="104"
        width="7"
        height="46"
        rx="1.5"
      />
      {/* Hacker: hoodie, hood and the shadow of the face */}
      <path
        className={styles.hoodie}
        d="M202 178 L206 128 Q208 116 222 114 L238 114 Q250 116 250 130 L246 178 Z"
      />
      <circle className={styles.hoodie} cx="229" cy="98" r="18" />
      <circle className={styles.face} cx="237" cy="99" r="11" />
      <path className={styles.sleeve} d="M236 128 L262 150 L298 151" />
    </g>
  );
}

/**
 * The arena as a flat picture, for a browser without WebGL or a scene that
 * failed: the same stage seen from the front. The rack's lights take the
 * leader's color as in 3D, mixed in CSS from the tokens, and the beacon
 * says whether a fault is active. The text alternative is on the stage
 * around it.
 */
export function ArenaStill({
  view,
  caption,
}: {
  view: ArenaView;
  caption?: string;
}) {
  const lean = Math.round(Math.abs(view.mix) * 100);
  const light = {
    "--arena-mix": `${lean}%`,
  } as CSSProperties;
  return (
    <div className={styles.still}>
      <svg
        className={styles.picture}
        viewBox="0 40 1000 220"
        preserveAspectRatio="xMidYMid meet"
        aria-hidden="true"
        focusable="false"
      >
        <ellipse className={styles.ring} cx="500" cy="232" rx="432" ry="38" />
        <ellipse className={styles.floor} cx="500" cy="232" rx="404" ry="32" />
        <Station side="red" />
        <Station side="blue" />
        <ellipse className={styles.shade} cx="500" cy="230" rx="78" ry="12" />
        <g
          className={classNames(
            styles.lights,
            view.mix < 0 && styles.leadRed,
            view.mix > 0 && styles.leadBlue,
          )}
          style={light}
        >
          <ellipse className={styles.pool} cx="500" cy="232" rx="150" ry="22" />
          <rect
            className={styles.rack}
            x="452"
            y="60"
            width="96"
            height="170"
            rx="5"
          />
          {Array.from({ length: 7 }, (_, unit) => (
            <g key={unit}>
              <rect
                className={styles.unit}
                x="461"
                y={200 - unit * 21}
                width="78"
                height="15"
                rx="2"
              />
              <rect
                className={styles.light}
                x="466"
                y={206 - unit * 21}
                width="24"
                height="3"
                rx="1.5"
              />
              {Array.from({ length: 5 }, (_, led) => (
                <rect
                  key={led}
                  className={styles.light}
                  x={498 + led * 7.5}
                  y={205 - unit * 21}
                  width="4.5"
                  height="4.5"
                  rx="1"
                />
              ))}
            </g>
          ))}
          <rect
            className={styles.light}
            x="453"
            y="66"
            width="3"
            height="158"
            rx="1.5"
          />
          <rect
            className={styles.light}
            x="544"
            y="66"
            width="3"
            height="158"
            rx="1.5"
          />
        </g>
        <circle
          className={classNames(styles.beacon, styles[view.health])}
          cx="500"
          cy="53"
          r="6"
        />
      </svg>
      {caption !== undefined && <p className={styles.caption}>{caption}</p>}
    </div>
  );
}
