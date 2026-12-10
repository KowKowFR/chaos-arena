import { useEffect, useRef, useState } from "react";
import styles from "./Fight.module.css";
import {
  createFightStage,
  type FightColors,
  type FightStage,
} from "./stage.ts";
import type { FightBeat } from "./story.ts";
import type { Defences } from "../types/index.ts";

export interface FightCanvasProps {
  beat: FightBeat;
  /** Whether WebGL runs on the graphics card (else in software). */
  hardware: boolean;
  reducedMotion: boolean;
  /** Whether the scene is on screen in a visible tab. */
  running: boolean;
  /** Blue's armour: the preventive defences that are on. */
  defences?: Defences;
}

/** The colors of the scene, from the design tokens of the page. */
function colorsOfPage(): FightColors {
  const style = getComputedStyle(document.documentElement);
  const read = (name: string, fallback: string) => {
    const value = style.getPropertyValue(name).trim();
    return /^#[0-9a-f]{6}$/i.test(value) ? value : fallback;
  };
  return {
    red: read("--re", "#e5484d"),
    blue: read("--bl", "#5b7cfa"),
    floor: read("--sf2", "#2a2c33"),
    line: read("--tx", "#ededed"),
    skin: "#e0b48c",
  };
}

/**
 * The fight (`stage.ts`) in a canvas of its own, loaded on demand with
 * Babylon.js. A failure is thrown to the error boundary around it, which
 * shows the still picture.
 */
export default function FightCanvas({
  beat,
  hardware,
  reducedMotion,
  running,
  defences,
}: FightCanvasProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<FightStage | null>(null);
  const [initial] = useState(() => ({
    beat,
    hardware,
    reducedMotion,
    running,
    defences,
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
    let stage: FightStage;
    try {
      stage = createFightStage(canvas, {
        ...initial,
        colors: colorsOfPage(),
        onError: (error) => setFailure({ error }),
      });
    } catch (error) {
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

  useEffect(() => {
    stageRef.current?.update(beat);
  }, [beat]);
  useEffect(() => {
    stageRef.current?.setReducedMotion(reducedMotion);
  }, [reducedMotion]);
  useEffect(() => {
    stageRef.current?.setRunning(running);
  }, [running]);
  useEffect(() => {
    stageRef.current?.setDefences(defences);
  }, [defences]);

  return <div ref={hostRef} className={styles.host} aria-hidden="true" />;
}
