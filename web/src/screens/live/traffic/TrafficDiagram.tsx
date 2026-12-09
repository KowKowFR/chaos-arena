import type { CSSProperties } from "react";
import { messages } from "../../../i18n/index.ts";
import "../../../motion/motion.css";
import type { Service } from "../../../types/index.ts";
import { classNames } from "../../../ui/classNames.ts";
import styles from "./TrafficMap.module.css";
import {
  EDGES,
  SERVICES,
  type EdgeId,
  type ServiceReading,
  type TrafficState,
} from "./trafficState.ts";
import { formatDeltaMs } from "./trafficText.ts";

const t = messages.live.traffic;

// Geometry of design/reference/03-live.dc.html, in units of its
// `0 0 420 180` view box: three 96 x 44 boxes on one row, 54 apart, and
// postgres under tasks.
const NODE_WIDTH = 96;
const NODE_X: Record<Service, number> = {
  gateway: 12,
  tasks: 162,
  notifier: 312,
};
/** The line the calls travel on. */
const FLOW_Y = 70;
/** Dots on each call, as the mockup: three, then two. */
const DOTS: Record<EdgeId, number> = {
  "gateway-tasks": 3,
  "tasks-notifier": 2,
};

function statusClass(reading: ServiceReading): string | false {
  return (
    (reading.status === "slow" && styles.slow) ||
    (reading.status === "silent" && styles.silent)
  );
}

/** What is written above a call: the rise of a slow one, or that it is silent. */
function edgeLabel(reading: ServiceReading): string | null {
  if (reading.status === "slow" && reading.delta !== null) {
    return formatDeltaMs(reading.delta);
  }
  return reading.status === "silent" ? t.edgeSilent : null;
}

interface TrafficDiagramProps {
  traffic: TrafficState;
  /**
   * Whether dots travel along the calls. When they do not (no fresh
   * reading, or reduced motion), a chevron gives the direction instead.
   */
  animated: boolean;
  /**
   * The services Red attacked, once the round is over: one, or two for a
   * combined attack on two services. Empty before.
   */
  attacked: readonly Service[];
  /** Text alternative: the situation in words. */
  label: string;
}

/**
 * The diagram of the traffic map: gateway → tasks → notifier, and postgres
 * under tasks, drawn as the mockup draws it.
 *
 * A call takes the state of the service it leads to (trafficState.ts): blue
 * dots while that service answers, a red dashed line with red, slower dots
 * and the rise of its p95 when it is slow, a dotted line and no dot when it
 * reports nothing. Postgres has no reading in the stream and so no state.
 */
export function TrafficDiagram({
  traffic,
  animated,
  attacked,
  label,
}: TrafficDiagramProps) {
  return (
    <svg
      className={styles.map}
      viewBox="0 0 420 180"
      role="img"
      aria-label={label}
      data-flow={animated ? "animated" : "static"}
    >
      <line className={styles.line} x1="210" y1="92" x2="210" y2="128" />

      {EDGES.map(({ id, from, to }) => {
        const reading = traffic.edges[id];
        const start = NODE_X[from] + NODE_WIDTH;
        const end = NODE_X[to];
        const flowing =
          animated &&
          reading.status !== "unknown" &&
          reading.status !== "silent";

        return (
          <g
            key={id}
            className={classNames(styles.edge, statusClass(reading))}
            data-edge={id}
            data-status={reading.status}
          >
            <line
              className={styles.line}
              x1={start}
              y1={FLOW_Y}
              x2={end}
              y2={FLOW_Y}
            />
            {flowing ? (
              Array.from({ length: DOTS[id] }, (_, index) => (
                <circle
                  key={index}
                  className={`motion-flow ${styles.dot}`}
                  cx={start}
                  cy={FLOW_Y}
                  r="3.5"
                  style={{ "--flow-phase": index / DOTS[id] } as CSSProperties}
                />
              ))
            ) : (
              <path
                className={styles.chevron}
                d={`M${end - 10} ${FLOW_Y - 5}l5 5-5 5`}
              />
            )}
          </g>
        );
      })}

      {SERVICES.map((name) => {
        const reading = traffic.services[name];
        const failing = name === "gateway" && traffic.errors.status === "high";
        const center = NODE_X[name] + NODE_WIDTH / 2;

        return (
          <g
            key={name}
            className={classNames(
              styles.node,
              statusClass(reading),
              failing && styles.slow,
            )}
            data-service={name}
            data-status={reading.status}
            data-errors={name === "gateway" ? traffic.errors.status : undefined}
            data-attacked={attacked.includes(name) ? "true" : undefined}
          >
            <rect
              className={styles.box}
              x={NODE_X[name]}
              y="48"
              width={NODE_WIDTH}
              height="44"
              rx="10"
            />
            <text className={styles.name} x={center} y="75">
              {name}
            </text>
            {attacked.includes(name) && (
              <>
                <rect
                  className={styles.chip}
                  x={center - 33}
                  y="30.5"
                  width="8"
                  height="8"
                  rx="3"
                />
                <text className={styles.mark} x={center - 20} y="38">
                  {t.attacked}
                </text>
              </>
            )}
          </g>
        );
      })}

      <rect
        className={styles.box}
        x={NODE_X.tasks}
        y="128"
        width={NODE_WIDTH}
        height="40"
        rx="10"
      />
      <text className={styles.database} x="210" y="153">
        postgres
      </text>

      {EDGES.map(({ id, from, to }) => {
        const reading = traffic.edges[id];
        const text = edgeLabel(reading);
        return (
          text !== null && (
            <text
              key={id}
              className={classNames(styles.edgeLabel, statusClass(reading))}
              x={(NODE_X[from] + NODE_WIDTH + NODE_X[to]) / 2}
              y="58"
              data-edge-label={id}
            >
              {text}
            </text>
          )
        );
      })}
    </svg>
  );
}
