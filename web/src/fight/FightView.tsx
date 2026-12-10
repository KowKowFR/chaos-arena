import { lazy, Suspense, useEffect, useState } from "react";
import { messages } from "../i18n/index.ts";
import { useMotionGate } from "../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../motion/usePrefersReducedMotion.ts";
import { ArenaBoundary } from "../screens/live/arena/ArenaBoundary.tsx";
import { supportsWebGL } from "../screens/live/arena/webgl.ts";
import styles from "./Fight.module.css";
import type { Callouts } from "./callouts.ts";
import type { FightBeat } from "./story.ts";

const t = messages.fight;

/**
 * The 3D scene and Babylon.js, in a chunk of their own: downloaded the first
 * time a fight is shown, never by a screen without one.
 */
const FightCanvas = lazy(() => import("./FightCanvas.tsx"));

interface FightViewProps {
  beat: FightBeat;
  /** Whether the caption is announced when it changes: the live round. */
  announce?: boolean;
  /** What each side's move does, in a bubble over it. */
  callouts?: Callouts;
  /** Told whether the scene is on screen in a visible tab. */
  onRunningChange?: (running: boolean) => void;
}

/**
 * The two fighters and, under them, what just happened in one sentence.
 * The still picture stands in where WebGL is missing or the scene fails.
 */
export function FightView({
  beat,
  announce = false,
  callouts,
  onRunningChange,
}: FightViewProps) {
  const [webgl] = useState(supportsWebGL);
  const reducedMotion = usePrefersReducedMotion();
  const { observe, running, state } = useMotionGate<HTMLDivElement>();
  useEffect(() => {
    onRunningChange?.(running);
  }, [running, onRunningChange]);
  const sport = t.sports[beat.sport];
  const still = <p className={styles.still}>{t.still}</p>;

  return (
    <figure className={styles.figure}>
      <div
        ref={observe}
        className={styles.scene}
        role="img"
        aria-label={t.label(sport, beat.caption)}
        data-motion={state}
      >
        <span className={`${styles.corner} ${styles.red}`} aria-hidden="true">
          {t.red}
        </span>
        <span className={`${styles.corner} ${styles.blue}`} aria-hidden="true">
          {t.blue}
        </span>
        <span className={styles.sport} aria-hidden="true">
          {sport}
        </span>
        {callouts?.red && (
          <span
            key={`red-${callouts.red}`}
            className={`${styles.bubble} ${styles.bubbleRed}`}
            aria-hidden="true"
          >
            {callouts.red}
          </span>
        )}
        {callouts?.blue && (
          <span
            key={`blue-${callouts.blue}`}
            className={`${styles.bubble} ${styles.bubbleBlue}`}
            aria-hidden="true"
          >
            {callouts.blue}
          </span>
        )}
        {webgl ? (
          <ArenaBoundary fallback={still}>
            <Suspense fallback={null}>
              <FightCanvas
                beat={beat}
                reducedMotion={reducedMotion}
                running={running}
              />
            </Suspense>
          </ArenaBoundary>
        ) : (
          still
        )}
      </div>
      <figcaption
        className={styles.caption}
        aria-live={announce ? "polite" : undefined}
      >
        {beat.caption}
        {callouts?.red && (
          <span className={styles.detail}>
            {" "}
            <b className={styles.redText}>{t.redShort}</b> {callouts.red}.
          </span>
        )}
        {callouts?.blue && (
          <span className={styles.detail}>
            {" "}
            <b className={styles.blueText}>{t.blueShort}</b> {callouts.blue}.
          </span>
        )}
      </figcaption>
    </figure>
  );
}
