import { useEffect, useRef, useState } from "react";
import styles from "./ArenaCard.module.css";
import type { ArenaPalette } from "./palette.ts";
import { createArenaStage, type ArenaStage } from "./stage.ts";
import type { ArenaView } from "./view.ts";

export interface ArenaCanvasProps {
  view: ArenaView;
  palette: ArenaPalette;
  reducedMotion: boolean;
  /** Whether the scene is on screen in a visible tab. */
  running: boolean;
}

/**
 * The 3D arena (`stage.ts`) in a canvas of its own. Loaded on demand by
 * ArenaCard.tsx, with Babylon.js, only on the Live screen.
 *
 * The canvas is created with the stage and removed with it, so a WebGL
 * context released on unmount is never reused. A failure, when the stage is
 * created or later while it draws, is thrown to the error boundary around
 * this component, which shows the still picture instead.
 */
export default function ArenaCanvas({
  view,
  palette,
  reducedMotion,
  running,
}: ArenaCanvasProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<ArenaStage | null>(null);
  // What the stage starts with; the effects below keep it up to date.
  const [initial] = useState(() => ({
    view,
    palette,
    reducedMotion,
    running,
  }));
  const [failure, setFailure] = useState<{ error: unknown } | null>(null);
  if (failure !== null) {
    throw failure.error;
  }

  useEffect(() => {
    const host = hostRef.current;
    if (host === null) {
      return;
    }
    const canvas = document.createElement("canvas");
    canvas.className = styles.canvas;
    host.append(canvas);
    let stage: ArenaStage;
    try {
      stage = createArenaStage(canvas, {
        ...initial,
        onError: (error) => setFailure({ error }),
      });
    } catch (error) {
      // No WebGL after all, or no context left: to the error boundary.
      canvas.remove();
      throw error;
    }
    stageRef.current = stage;
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => stage.resize());
    observer?.observe(host);
    return () => {
      observer?.disconnect();
      stageRef.current = null;
      stage.dispose();
      canvas.remove();
    };
  }, [initial]);

  // The screen's pixel ratio changes when the window moves to another
  // screen, without the canvas changing size.
  useEffect(() => {
    if (typeof window.matchMedia !== "function") {
      return;
    }
    let query: MediaQueryList | undefined;
    let ratio = 0;
    const watch = () => {
      query?.removeEventListener("change", changed);
      ratio = window.devicePixelRatio;
      query = window.matchMedia(`(resolution: ${ratio}dppx)`);
      query.addEventListener("change", changed);
    };
    function changed() {
      if (window.devicePixelRatio !== ratio) {
        stageRef.current?.resize();
        watch();
      }
    }
    watch();
    return () => query?.removeEventListener("change", changed);
  }, []);

  useEffect(() => {
    stageRef.current?.update(view);
  }, [view]);
  useEffect(() => {
    stageRef.current?.setPalette(palette);
  }, [palette]);
  useEffect(() => {
    stageRef.current?.setReducedMotion(reducedMotion);
  }, [reducedMotion]);
  useEffect(() => {
    stageRef.current?.setRunning(running);
  }, [running]);

  return <div ref={hostRef} className={styles.host} aria-hidden="true" />;
}
