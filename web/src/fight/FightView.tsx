import { Jargon } from "../ui/Jargon.tsx";
import { lazy, Suspense, useEffect, useState } from "react";
import { messages } from "../i18n/index.ts";
import { useMotionGate } from "../motion/useMotionGate.ts";
import { usePrefersReducedMotion } from "../motion/usePrefersReducedMotion.ts";
import styles from "./Fight.module.css";
import { FightBoundary } from "./FightBoundary.tsx";
import { FightStill } from "./FightStill.tsx";
import { webglLevel } from "./webgl.ts";
import { classNames } from "../ui/classNames.ts";
import type { BodyInput } from "./body.ts";
import { BodyView } from "./BodyView.tsx";
import type { Callouts } from "./callouts.ts";
import type { FightBeat } from "./story.ts";
import { defencesOn } from "../rules/defences.ts";
import type { Defences } from "../types/index.ts";

const t = messages.fight;
const d = messages.defences;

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
  /**
   * The public facts the human-body view is drawn from: with them, a click
   * on the fighters (or the button under them) shows the app as a body.
   */
  body?: BodyInput;
  /**
   * Who plays each side, when the tournament is known (« Joueur A »): the
   * players keep their name when roles swap.
   */
  players?: { red: string; blue: string };
  /** Told whether the scene is on screen in a visible tab. */
  onRunningChange?: (running: boolean) => void;
  /** The preventive defences of the match: Blue wears them as armour. */
  defences?: Defences;
}

/**
 * The two fighters and, under them, what just happened in one sentence.
 * The still picture stands in where WebGL is missing or the scene fails.
 */
export function FightView({
  beat,
  announce = false,
  callouts,
  body,
  players,
  onRunningChange,
  defences,
}: FightViewProps) {
  const armour = defencesOn(defences);
  const [showBody, setShowBody] = useState(false);
  const [level] = useState(webglLevel);
  const reducedMotion = usePrefersReducedMotion();
  const { observe, running, state } = useMotionGate<HTMLDivElement>();
  useEffect(() => {
    onRunningChange?.(running);
  }, [running, onRunningChange]);
  const sport = t.sports[beat.sport];

  return (
    <figure className={styles.figure}>
      <div
        ref={observe}
        className={classNames(styles.scene, body && styles.clickable)}
        onClick={body ? () => setShowBody((shown) => !shown) : undefined}
        title={body ? t.body.hint : undefined}
        role="img"
        aria-label={t.label(sport, beat.caption)}
        data-motion={state}
      >
        <span className={`${styles.corner} ${styles.red}`} aria-hidden="true">
          {players ? `${players.red} · ${t.red}` : t.red}
        </span>
        <span className={`${styles.corner} ${styles.blue}`} aria-hidden="true">
          {players ? `${players.blue} · ${t.blue}` : t.blue}
        </span>
        {armour.length > 0 && (
          <span
            className={styles.armour}
            aria-hidden="true"
            onClick={(event) => event.stopPropagation()}
          >
            <span className={styles.armourBadge}>
              {d.armour} · {armour.length}
            </span>
            <span className={styles.armourList}>
              {armour.map((key) => (
                <span key={key} className={styles.armourItem}>
                  <b>{d.items[key].piece}</b> {d.items[key].label}
                  <span className={styles.armourParries}>
                    {d.parriesLabel} {d.items[key].parries}
                  </span>
                </span>
              ))}
            </span>
          </span>
        )}
        <span className={styles.sport} aria-hidden="true">
          {sport}
        </span>
        {callouts?.red && (
          <span
            key={`red-${callouts.red}`}
            className={`${styles.bubble} ${styles.bubbleRed}`}
            aria-hidden="true"
          >
            <span className={styles.bubbleWho}>{t.red}</span>
            <span className={styles.bubbleText}>{callouts.red}</span>
          </span>
        )}
        {callouts?.blue && (
          <span
            key={`blue-${callouts.blue}`}
            className={`${styles.bubble} ${styles.bubbleBlue}`}
            aria-hidden="true"
          >
            <span className={styles.bubbleWho}>{t.blue}</span>
            <span className={styles.bubbleText}>{callouts.blue}</span>
          </span>
        )}
        {level === "none" ? (
          <FightStill note={t.still} />
        ) : (
          <FightBoundary
            fallback={(reason) =>
              reason === "load" ? (
                <FightStill note={t.loadFailed} reload />
              ) : (
                <FightStill note={t.drawFailed} />
              )
            }
          >
            <Suspense fallback={<FightStill />}>
              <FightCanvas
                beat={beat}
                hardware={level === "hardware"}
                reducedMotion={reducedMotion}
                running={running}
                defences={defences}
              />
            </Suspense>
          </FightBoundary>
        )}
      </div>
      <figcaption
        className={styles.caption}
        aria-live={announce ? "polite" : undefined}
      >
        <Jargon text={beat.caption} />
        {armour.length > 0 && (
          <span className={styles.detail}>
            {" "}
            {d.armourCaption(armour.map((key) => d.items[key].label))}
          </span>
        )}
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
      {body && (
        <button
          type="button"
          className={styles.bodyToggle}
          aria-expanded={showBody}
          onClick={() => setShowBody((shown) => !shown)}
        >
          {showBody ? t.body.close : t.body.open}
        </button>
      )}
      {body && showBody && <BodyView input={body} />}
    </figure>
  );
}
