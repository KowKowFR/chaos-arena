import { lazy, Suspense, useId, useState } from "react";
import { useSearchParams } from "react-router";
import { messages } from "../../../i18n/index.ts";
import { usePrefersReducedMotion } from "../../../motion/usePrefersReducedMotion.ts";
import { useMotionGate } from "../../../motion/useMotionGate.ts";
import { Card } from "../../../ui/Card.tsx";
import { VisuallyHidden } from "../../../ui/VisuallyHidden.tsx";
import { ArenaBoundary } from "./ArenaBoundary.tsx";
import styles from "./ArenaCard.module.css";
import { ArenaStill } from "./ArenaStill.tsx";
import { useArenaShown } from "./preference.ts";
import { useArenaPalette, useArenaView } from "./useArenaView.ts";
import { describeArena, type ArenaView } from "./view.ts";
import { supportsWebGL } from "./webgl.ts";

const t = messages.live.arena;

/**
 * The 3D scene and Babylon.js, in a chunk of their own: downloaded the first
 * time the arena is shown on the Live screen, never by another screen.
 */
const ArenaCanvas = lazy(() => import("./ArenaCanvas.tsx"));

/**
 * The scene, or its still picture where WebGL is missing or the scene
 * fails. Mounted only while the arena is shown: hiding it disposes the
 * engine.
 */
function ArenaScene({ view }: { view: ArenaView }) {
  const [webgl] = useState(supportsWebGL);
  const palette = useArenaPalette();
  const reducedMotion = usePrefersReducedMotion();
  const { observe, running, state } = useMotionGate<HTMLDivElement>();
  const still = <ArenaStill view={view} caption={t.still} />;

  return (
    <div
      ref={observe}
      className={styles.scene}
      role="img"
      aria-label={describeArena(view)}
      data-motion={state}
    >
      {webgl ? (
        <ArenaBoundary fallback={still}>
          <Suspense fallback={null}>
            <ArenaCanvas
              view={view}
              palette={palette}
              reducedMotion={reducedMotion}
              running={running}
            />
          </Suspense>
        </ArenaBoundary>
      ) : (
        still
      )}
    </div>
  );
}

/** Chevron of the button: down when the arena is shown. */
function Chevron() {
  return (
    <svg
      className={styles.chevron}
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M4 6l4 4 4-4" />
    </svg>
  );
}

/**
 * The arena (design/DESIGN.md §6.4.1): the red and the blue hacker at
 * their desks, face to face, the server rack between them. Each hacker
 * types while its side acts; the rack takes the color of the side that
 * leads on points. The user can hide it, and the choice is remembered in
 * this browser.
 *
 * It shows activity only: never what a side wrote or which fault Red chose
 * (`view.ts`).
 */
export function ArenaCard() {
  const titleId = useId();
  const stageId = useId();
  const [searchParams] = useSearchParams();
  const view = useArenaView(searchParams.get("demo") === "1");
  const [shown, setShown] = useArenaShown();

  return (
    <Card as="section" className={styles.card} aria-labelledby={titleId}>
      <div className={styles.header}>
        <h2 id={titleId} className={styles.title}>
          {t.title} <span className={styles.role}>· {t.role}</span>
        </h2>
        <button
          type="button"
          className={styles.toggle}
          aria-expanded={shown}
          aria-controls={stageId}
          onClick={() => setShown(!shown)}
        >
          <Chevron />
          {shown ? t.hide : t.show}
          <VisuallyHidden>{t.target}</VisuallyHidden>
        </button>
      </div>
      <div id={stageId} className={styles.stage} hidden={!shown}>
        {shown && <ArenaScene view={view} />}
      </div>
    </Card>
  );
}
